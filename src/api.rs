//! The HTTP service.
use crate::{history::*, hydrate::Files, search::*, site, store::*, text};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

pub struct App {
    /// The release answers come from, such as "2026-11".
    release: Option<String>,
    pub e: Engine,
    pub s: Store,
    pub h: History,
    pub site: std::sync::RwLock<Arc<site::Site>>,
    facts: site::Facts,
    limit: Mutex<HashMap<IpAddr, Use>>,
    batches: tokio::sync::Semaphore,
    n: AtomicU64,
    us: AtomicU64,
    pub set: Settings,
    /// What is wrong with the upkeep, by task. Shown by /healthz and /metrics.
    faults: Mutex<BTreeMap<&'static str, &'static str>>,
}
pub struct Settings {
    pub listen: SocketAddr,
    pub open: bool,
    pub proxies: Vec<Range>,
    pub refresh_days: u64,
    pub backup_dir: Option<PathBuf>,
    pub admin: Option<Arc<crate::admin::Admin>>,
}
/// An address, or a range of them such as 10.89.0.0/16.
#[derive(Clone, Debug)]
pub struct Range(IpAddr, u32);
impl std::str::FromStr for Range {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (a, n) = s.trim().split_once('/').map_or((s.trim(), None), |x| (x.0, Some(x.1)));
        let a: IpAddr = a.parse().map_err(|_| format!("{s} is not an IP address or range"))?;
        let most = if a.is_ipv4() { 32 } else { 128 };
        let n = n.map_or(Ok(most), str::parse).ok().filter(|n| *n <= most).ok_or(format!("{s} has a bad prefix length"))?;
        Ok(Self(a, n))
    }
}
impl Range {
    fn has(&self, ip: IpAddr) -> bool {
        match (self.0, ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => (u32::from(a) ^ u32::from(b)).checked_shr(32 - self.1).unwrap_or(0) == 0,
            (IpAddr::V6(a), IpAddr::V6(b)) => (u128::from(a) ^ u128::from(b)).checked_shr(128 - self.1).unwrap_or(0) == 0,
            _ => false,
        }
    }
}
/// What one address has used without a key: burst left, when that was worked out, and the website's searches since `day`.
struct Use {
    left: f64,
    at: Instant,
    day: Instant,
    site: u32,
}
type S = State<Arc<App>>;
const PER_SEC: f64 = 10.0;
const BURST: f64 = 40.0;
/// Calls a day the website's own search box may make from one address when keys are required.
const SITE_DAY: u32 = 1000;
const FREE_ROWS: usize = 100;
const MAX_ROWS: usize = 100_000;

pub struct Oops(StatusCode, &'static str, String);
impl IntoResponse for Oops {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": { "code": self.1, "message": self.2, "docs": "/docs/errors" } }))).into_response()
    }
}
fn bad(m: impl Into<String>) -> Oops {
    Oops(StatusCode::BAD_REQUEST, "bad_request", m.into())
}
type R = Result<Response, Oops>;

/// Unknown parameters are refused, so a typo like `limt=` is an error and not a silent default.
fn args(
    q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>,
    ok: &[&str],
) -> Result<HashMap<String, String>, Oops> {
    let mut m = q.map_err(|e| bad(e.body_text()))?.0;
    m.remove("key");
    if let Some(k) = m.keys().find(|k| !ok.contains(&k.as_str())) {
        return Err(bad(format!("Unknown parameter '{k}'. This endpoint takes {}.", ok.join(", "))));
    }
    Ok(m)
}
fn num<T: std::str::FromStr + PartialOrd + std::fmt::Display>(
    m: &HashMap<String, String>,
    k: &str,
    d: Option<T>,
    lo: T,
    hi: T,
) -> Result<T, Oops> {
    let Some(v) = m.get(k) else { return d.ok_or_else(|| bad(format!("Missing '{k}'."))) };
    v.trim().parse::<T>().ok().filter(|x| *x >= lo && *x <= hi).ok_or_else(|| bad(format!("'{k}' must be a number from {lo} to {hi}.")))
}
fn flag(m: &HashMap<String, String>, k: &str) -> Result<bool, Oops> {
    match m.get(k).map(String::as_str) {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        _ => Err(bad(format!("'{k}' must be true or false."))),
    }
}
const FIELDS: [&str; 6] = ["unit", "number", "street", "suburb", "state", "postcode"];
/// One line of text from `q`, or from the separate fields.
fn line(f: &dyn Fn(&str) -> Option<String>) -> Result<String, Oops> {
    let g = |k: &str| f(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let q = g("q");
    let parts: Vec<Option<String>> = FIELDS.iter().map(|k| g(k)).collect();
    let o = match q {
        Some(q) if parts.iter().all(Option::is_none) => q,
        Some(_) => return Err(bad("Send either 'q' or separate fields, not both.")),
        None => {
            let [u, n, s, l, st, p] = &parts[..] else { unreachable!() };
            let mut o = String::new();
            if let Some(u) = u {
                o.push_str(&if u.contains(' ') { format!("{u}, ") } else { format!("Unit {u}, ") });
            }
            for x in [n, s].into_iter().flatten() {
                o.push_str(x);
                o.push(' ');
            }
            if !o.is_empty() {
                o.push_str(", ");
            }
            for x in [l, st, p].into_iter().flatten() {
                o.push_str(x);
                o.push(' ');
            }
            o.trim().to_string()
        }
    };
    if o.is_empty() {
        return Err(bad("Nothing to search for. Send 'q', or some of unit, number, street, suburb, state and postcode."));
    }
    if o.len() > 300 {
        return Err(bad("The query is longer than 300 bytes."));
    }
    Ok(o)
}
/// The address column with the suburb, state and postcode columns after it. What the address already ends with is
/// not repeated. Only its end counts: "12 Richmond Rd" does not say Richmond.
fn joined(full: &str, suburb: &str, state: &str, pc: &str) -> String {
    let mut t = text::tokens(full, false);
    let mut add = vec![];
    if matches!(t.last().map(String::as_str), Some("AUSTRALIA" | "AUS")) {
        t.pop();
    }
    let digits = |x: &String| x.len() == 4 && x.bytes().all(|b| b.is_ascii_digit());
    if t.len() > 1 && t.last().is_some_and(digits) {
        if t.last().map(String::as_str) != Some(pc) && !pc.is_empty() {
            add.push(pc);
        }
        t.pop();
    } else {
        add.push(pc);
    }
    match text::state_tail(&t).filter(|x| x.1 < t.len()) {
        Some((s, n)) => {
            let same = text::state_tail(&text::tokens(state, false)).is_none_or(|x| x.0 == s);
            if !same {
                add.push(state);
            }
            t.truncate(t.len() - n);
        }
        None => add.push(state),
    }
    let s = text::tokens(suburb, false);
    if !(t.len() > s.len() && t.ends_with(&s)) {
        add.push(suburb);
    }
    let mut o = full.to_string();
    for x in add.iter().rev().filter(|x| !x.is_empty()) {
        o.push_str(", ");
        o.push_str(x);
    }
    o
}
/// UTF-8, or failing that the Windows-1252 that Excel saves a CSV in.
fn utf8(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if std::str::from_utf8(b).is_ok() {
        return b.into();
    }
    const HIGH: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™',
        'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ];
    b.iter().map(|b| if (128..160).contains(b) { HIGH[*b as usize - 128] } else { *b as char }).collect::<String>().into_bytes().into()
}
fn geojson(r: &[Place]) -> Value {
    json!({ "type": "FeatureCollection", "features": r.iter().map(|p| { let mut v = json!(p); v.as_object_mut().unwrap().remove("location"); json!({ "type": "Feature", "geometry": { "type": "Point", "coordinates": [p.location.lon, p.location.lat] }, "properties": v }) }).collect::<Vec<_>>() })
}
fn ms(t: Instant) -> f64 {
    (t.elapsed().as_secs_f64() * 1e6).round() / 1000.0
}

impl App {
    pub fn new(e: Engine, s: Store, h: History, brand: crate::brand::Brand, set: Settings) -> Self {
        let facts = site::Facts {
            count: e.current,
            landmarks: e.places.as_ref().map_or(0, |p| p.spots.len()),
            release: e.d.meta.get(0).into(),
            admin: set.admin.is_some(),
        };
        Self {
            release: crate::build::release_id(e.d.meta.get(0)),
            e,
            s,
            h,
            site: Arc::new(site::Site::new(&facts, brand)).into(),
            facts,
            limit: Default::default(),
            batches: tokio::sync::Semaphore::new(2),
            n: AtomicU64::new(0),
            us: AtomicU64::new(0),
            set,
            faults: Default::default(),
        }
    }
    /// Whether this is a proxy in front of the server, or a program beside it.
    pub fn site(&self) -> Arc<site::Site> {
        self.site.read().unwrap().clone()
    }
    /// Takes in keys and branding that were changed, here or by another command.
    pub fn reload(&self) -> Result<()> {
        self.s.reload()?;
        let b = crate::brand::load(&rusqlite::Connection::open(&self.s.path)?)?;
        if b != self.site().brand {
            *self.site.write().unwrap() = Arc::new(site::Site::new(&self.facts, b));
        }
        Ok(())
    }
    pub fn troubles(&self) -> Vec<&'static str> {
        self.faults.lock().unwrap().values().copied().collect()
    }
    fn near(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        ip.is_loopback() || self.set.proxies.iter().any(|r| r.has(ip))
    }
    fn note(&self, endpoint: &'static str, q: &str, a: &Answer, log: bool) {
        let (o, hard) = match (a.status, a.results.first().and_then(|p| p.confidence)) {
            (Status::NotFound, _) => ("not_found", true),
            (Status::Ambiguous, _) => ("ambiguous", true),
            (_, Some(Confidence::Low)) => ("low", true),
            (_, Some(Confidence::Medium)) => ("medium", true),
            (_, Some(Confidence::High)) => ("high", false),
            _ => ("exact", false),
        };
        self.s.send(Event::Count { endpoint, outcome: o });
        if hard && log {
            self.s.send(Event::Hard {
                query: text::tokens(q, true).join(" "),
                reason: o,
                answer: a.results.first().map(|p| p.address.clone()).unwrap_or_default(),
            });
        }
    }
}

async fn search(State(a): S, q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>) -> R {
    let t = Instant::now();
    let m = args(q, &["q", "unit", "number", "street", "suburb", "state", "postcode", "limit", "format", "log", "places"])?;
    let line = line(&|k| m.get(k).cloned())?;
    let n = num(&m, "limit", Some(5usize), 1, 20)?;
    let (places, log) = (flag(&m, "places")?, flag(&m, "log")?);
    // A hard search can take tens of milliseconds, and must not hold up the others on this thread.
    let r = tokio::task::block_in_place(|| if places { a.e.search(&line, n) } else { a.e.addresses(&line, n).0 });
    a.note("search", &line, &r, log);
    match m.get("format").map(String::as_str) {
        None | Some("json") => {}
        Some("geojson") => return Ok(Json(geojson(&r.results)).into_response()),
        Some(x) => return Err(bad(format!("Unknown format '{x}'. Use json or geojson."))),
    }
    Ok(Json(json!({ "query": line, "status": r.status, "release": a.release, "results": r.results, "took_ms": ms(t) })).into_response())
}
async fn suggest(State(a): S, q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>) -> R {
    let t = Instant::now();
    let m = args(q, &["q", "limit", "places"])?;
    let q = m.get("q").map(|s| s.trim()).unwrap_or("");
    if q.len() > 300 {
        return Err(bad("The query is longer than 300 bytes."));
    }
    let r = if q.is_empty() { vec![] } else { a.e.suggest(q, num(&m, "limit", Some(6usize), 1, 20)?, flag(&m, "places")?) };
    a.s.send(Event::Count { endpoint: "suggest", outcome: if r.is_empty() { "not_found" } else { "ok" } });
    Ok(Json(json!({ "query": q, "results": r, "took_ms": ms(t) })).into_response())
}
async fn reverse(State(a): S, q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>) -> R {
    let t = Instant::now();
    let m = args(q, &["lat", "lon", "limit", "radius", "format"])?;
    let (la, lo) = (num(&m, "lat", None, -90.0, 90.0)?, num(&m, "lon", None, -180.0, 180.0)?);
    let n = num(&m, "limit", Some(1usize), 1, 50)?;
    let d = num(&m, "radius", Some(1000.0), 1.0, 100_000.0)?;
    let r = a.e.reverse(la, lo, n, d);
    a.s.send(Event::Count { endpoint: "reverse", outcome: if r.is_empty() { "not_found" } else { "ok" } });
    match m.get("format").map(String::as_str) {
        None | Some("json") => {}
        Some("geojson") => return Ok(Json(geojson(&r)).into_response()),
        Some(x) => return Err(bad(format!("Unknown format '{x}'. Use json or geojson."))),
    }
    Ok(Json(json!({ "status": if r.is_empty() { Status::NotFound } else { Status::Ok }, "results": r, "took_ms": ms(t) })).into_response())
}
/// A release or a date: "2026-11" or "2026-11-30".
fn when(k: &str, v: &str) -> Result<String, Oops> {
    let v = v.trim();
    let ok = v.is_ascii()
        && matches!(v.len(), 7 | 10)
        && v.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
        && ("01"..="12").contains(&&v[5..7]);
    if ok { Ok(v.into()) } else { Err(bad(format!("'{k}' must look like 2026-11 or 2026-11-30."))) }
}
async fn address(
    State(a): S,
    Path(id): Path<String>,
    q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>,
) -> R {
    a.s.send(Event::Count { endpoint: "address", outcome: "ok" });
    if let Some(at) = args(q, &["at"])?.get("at") {
        let (at, k) = (when("at", at)?, id.to_ascii_uppercase());
        return match look(a.clone(), move |a| a.h.at(&a.e, &k, &at)).await? {
            Some(Ok(v)) => Ok(Json(v).into_response()),
            Some(Err(e)) => Err(bad(e)),
            None => Err(Oops(StatusCode::NOT_FOUND, "no_such_address", format!("No address has the id '{id}'."))),
        };
    }
    let i =
        a.e.by_id(&id.to_ascii_uppercase())
            .ok_or_else(|| Oops(StatusCode::NOT_FOUND, "no_such_address", format!("No address has the id '{id}'.")))?;
    Ok(Json(a.e.address(i)).into_response())
}
fn broke(e: anyhow::Error) -> Oops {
    tracing::error!("history: {e:#}");
    Oops(StatusCode::INTERNAL_SERVER_ERROR, "internal", "The history could not be read.".into())
}
/// Runs a history query off the async threads.
async fn look<T: Send + 'static>(a: Arc<App>, f: impl FnOnce(&App) -> Result<T> + Send + 'static) -> Result<T, Oops> {
    tokio::task::spawn_blocking(move || f(&a)).await.map_err(|e| broke(e.into()))?.map_err(broke)
}
async fn history(State(a): S, Path(id): Path<String>) -> R {
    a.s.send(Event::Count { endpoint: "history", outcome: "ok" });
    let id = id.to_ascii_uppercase();
    let k = id.clone();
    let v = look(a.clone(), move |a| a.h.address(&a.e, &k)).await?;
    v.map(|v| Json(v).into_response())
        .ok_or_else(|| Oops(StatusCode::NOT_FOUND, "no_such_address", format!("No address has the id '{id}'.")))
}
async fn landmark(State(a): S, Path((k, n)): Path<(String, String)>) -> R {
    a.s.send(Event::Count { endpoint: "history", outcome: "ok" });
    let id = format!("{k}/{n}");
    let x = id.clone();
    let v = if osm_of(&id).is_some() { look(a.clone(), move |a| a.h.landmark(&a.e, &x)).await? } else { None };
    v.map(|v| Json(v).into_response())
        .ok_or_else(|| Oops(StatusCode::NOT_FOUND, "no_such_landmark", format!("No landmark has the id '{id}'.")))
}
async fn recheck(State(a): S, axum::Extension(Keyed(keyed)): axum::Extension<Keyed>, b: Bytes) -> R {
    let t = Instant::now();
    let v: Vec<Stored> = serde_json::from_slice(&b)
        .map_err(|e| bad(format!("Send a JSON array of objects with 'id', and optionally 'address', 'lat', 'lon' and 'since': {e}")))?;
    let m = if keyed { MAX_ROWS } else { FREE_ROWS };
    if v.len() > m {
        return Err(Oops(StatusCode::PAYLOAD_TOO_LARGE, "too_many_rows", format!("{} rows sent; the limit is {m}.", v.len())));
    }
    for s in &v {
        if let Some(d) = &s.since {
            when("since", d)?;
        }
        if s.lat.is_some() != s.lon.is_some() {
            return Err(bad("Send 'lat' and 'lon' together."));
        }
    }
    let _p = a.batches.acquire().await.map_err(|_| bad("shutting down"))?;
    let r = look(a.clone(), move |a| a.h.recheck(&a.e, &v)).await?;
    a.s.send(Event::Count { endpoint: "recheck", outcome: "ok" });
    Ok(Json(json!({ "results": r, "took_ms": ms(t) })).into_response())
}
async fn releases(State(a): S) -> R {
    a.s.send(Event::Count { endpoint: "releases", outcome: "ok" });
    Ok(Json(look(a.clone(), |a| a.h.releases(&a.e)).await?).into_response())
}
async fn changes(State(a): S, q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>) -> R {
    let m = args(q, &["since", "of", "state", "type", "limit", "after"])?;
    let since = m.get("since").map(|s| s.trim()).ok_or_else(|| bad("Missing 'since'. Send a date or a release, such as 2026-11."))?;
    let since = when("since", since)?;
    let landmarks = match m.get("of").map(String::as_str) {
        None | Some("addresses") => false,
        Some("landmarks") => true,
        Some(x) => return Err(bad(format!("Unknown value '{x}' for 'of'. Use addresses or landmarks."))),
    };
    let state = match m.get("state") {
        Some(s) => {
            Some(text::STATES[text::state_tail(&text::tokens(s, false)).ok_or_else(|| bad(format!("Unknown state '{s}'.")))?.0 as usize])
        }
        None => None,
    };
    let mut kinds = vec![];
    for t in m.get("type").into_iter().flat_map(|t| t.split(',')).map(str::trim).filter(|t| !t.is_empty()) {
        kinds.push(*KINDS.iter().find(|k| **k == t).ok_or_else(|| bad(format!("Unknown type '{t}'. Use {}.", KINDS.join(", "))))?);
    }
    let f = Filter {
        since: if landmarks { since } else { since[..7].into() },
        landmarks,
        state,
        kinds,
        after: m.get("after").map(|_| num(&m, "after", None, 0, i64::MAX / 2)).transpose()?,
        limit: num(&m, "limit", Some(100usize), 1, 1000)?,
    };
    a.s.send(Event::Count { endpoint: "changes", outcome: "ok" });
    Ok(Json(look(a.clone(), move |a| a.h.changes(&a.e, &f)).await?).into_response())
}
async fn suburbs(State(a): S, q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>) -> R {
    let m = args(q, &["q", "state", "limit"])?;
    let q = m
        .get("q")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("Missing 'q'. Send a suburb name, the start of one, or a postcode."))?;
    let st = match m.get("state") {
        Some(s) => Some(text::state_tail(&text::tokens(s, false)).ok_or_else(|| bad(format!("Unknown state '{s}'.")))?.0),
        None => None,
    };
    let r = a.e.suburbs_like(q, st, num(&m, "limit", Some(50usize), 1, 500)?);
    a.s.send(Event::Count { endpoint: "suburbs", outcome: if r.is_empty() { "not_found" } else { "ok" } });
    Ok(Json(json!({ "query": q, "results": r })).into_response())
}
#[derive(Deserialize)]
struct Fb {
    query: String,
    expected: String,
    #[serde(default)]
    comment: String,
}
async fn feedback(State(a): S, b: Bytes) -> R {
    let f: Fb = serde_json::from_slice(&b).map_err(|e| bad(format!("Expected JSON with 'query' and 'expected': {e}")))?;
    if f.query.trim().is_empty() || f.expected.trim().is_empty() || f.query.len() + f.expected.len() + f.comment.len() > 2000 {
        return Err(bad("Send a non-empty 'query' and 'expected', under 2,000 bytes in all."));
    }
    a.s.send(Event::Feedback { query: f.query, expected: f.expected, comment: f.comment });
    Ok((StatusCode::ACCEPTED, Json(json!({ "status": "ok" }))).into_response())
}

#[derive(Clone, Copy)]
struct Keyed(bool);
async fn batch(
    State(a): S,
    q: Result<Query<HashMap<String, String>>, axum::extract::rejection::QueryRejection>,
    axum::Extension(Keyed(keyed)): axum::Extension<Keyed>,
    h: HeaderMap,
    b: Bytes,
) -> R {
    let places = flag(&args(q, &["places"])?, "places")?;
    let _p = a.batches.acquire().await.map_err(|_| bad("shutting down"))?;
    let csv = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("text/csv"));
    let cap = move |n: usize| -> Result<(), Oops> {
        let m = if keyed { MAX_ROWS } else { FREE_ROWS };
        if n > m {
            return Err(Oops(
                StatusCode::PAYLOAD_TOO_LARGE,
                "too_many_rows",
                format!("{n} rows sent; the limit is {m} {}.", if keyed { "per request" } else { "without a key" }),
            ));
        }
        Ok(())
    };
    let a2 = a.clone();
    tokio::task::spawn_blocking(move || -> R {
        let a = a2;
        let t = Instant::now();
        let one = |q: &Result<String, Oops>| -> Result<Answer, String> {
            match q {
                Ok(q) => {
                    let r = if places { a.e.search(q, 1) } else { a.e.addresses(q, 1).0 };
                    a.note("batch", q, &r, true);
                    Ok(r)
                }
                Err(e) => Err(e.2.clone()),
            }
        };
        if csv {
            let b = utf8(&b);
            let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(&b[..]);
            let head = r.headers().map_err(|e| bad(format!("Cannot read the CSV header: {e}")))?.clone();
            let find = |names: &[&str]| {
                head.iter().position(|c| {
                    names.contains(&c.trim().trim_start_matches('\u{feff}').to_ascii_lowercase().replace([' ', '-'], "_").as_str())
                })
            };
            let full = find(&["address", "q", "query", "full_address", "addr"]);
            let cols = [
                find(&["unit", "flat", "unit_number"]),
                find(&["number", "street_number", "house_number"]),
                find(&["street", "street_name", "street_address", "address1", "address_line_1", "address_1"]),
                find(&["suburb", "city", "town", "locality"]),
                find(&["state"]),
                find(&["postcode", "post_code", "zip", "postal_code"]),
            ];
            if full.is_none() && cols.iter().all(Option::is_none) {
                if head.len() == 1 && head[0].contains([';', '\t']) {
                    return Err(bad("The columns must be separated by commas."));
                }
                return Err(bad("No address column found. Name one 'address', or use street, suburb, state and postcode."));
            }
            let rows = r.records().collect::<Result<Vec<_>, _>>().map_err(|e| bad(format!("Cannot read the CSV: {e}")))?;
            cap(rows.len())?;
            let out: Vec<_> = rows
                .par_iter()
                .map(|w| {
                    let c = |i: Option<usize>| i.and_then(|i| w.get(i)).unwrap_or("").trim().to_string();
                    // "address" may hold the street part only, with suburb and postcode beside it.
                    let q = if full.is_some() {
                        let o = joined(&c(full), &c(cols[3]), &c(cols[4]), &c(cols[5]));
                        line(&|k| (k == "q").then(|| o.clone()))
                    } else {
                        line(&|k| FIELDS.iter().position(|f| *f == k).map(|i| c(cols[i])))
                    };
                    one(&q)
                })
                .collect();
            let mut o = csv::WriterBuilder::new().flexible(true).from_writer(vec![]);
            let io = |e: csv::Error| bad(e.to_string());
            o.write_record(head.iter().chain([
                "geoau_status",
                "geoau_confidence",
                "geoau_address",
                "geoau_type",
                "geoau_id",
                "geoau_lat",
                "geoau_lon",
                "geoau_accuracy",
                "geoau_notes",
            ]))
            .map_err(io)?;
            for (w, r) in rows.iter().zip(out) {
                let mut x: Vec<String> = w.iter().map(String::from).collect();
                x.resize(head.len(), String::new());
                match r {
                    Ok(r) => {
                        x.push(word(&r.status));
                        if let Some(p) = r.results.first() {
                            x.extend([
                                p.confidence.map(|c| word(&c)).unwrap_or_default(),
                                p.address.clone(),
                                p.kind.into(),
                                p.id.clone().unwrap_or_default(),
                                p.location.lat.to_string(),
                                p.location.lon.to_string(),
                                p.accuracy.into(),
                                p.notes.join("; "),
                            ]);
                        } else {
                            x.resize(head.len() + 9, String::new());
                        }
                    }
                    Err(e) => {
                        x.push("error".into());
                        x.resize(head.len() + 8, String::new());
                        x.push(e);
                    }
                }
                o.write_record(&x).map_err(io)?;
            }
            return Ok(
                ([(header::CONTENT_TYPE, "text/csv; charset=utf-8")], o.into_inner().map_err(|e| bad(e.to_string()))?).into_response()
            );
        }
        let v: Vec<Value> =
            serde_json::from_slice(&b).map_err(|e| bad(format!("Expected a JSON array of strings or objects, or a text/csv body: {e}")))?;
        cap(v.len())?;
        let r: Vec<Value> = v
            .par_iter()
            .map(|v| {
                let q = match v {
                    Value::String(s) => line(&|k| (k == "q").then(|| s.clone())),
                    Value::Object(m) => match m.keys().find(|k| !FIELDS.contains(&k.as_str()) && !matches!(k.as_str(), "q" | "ref")) {
                        Some(k) => Err(bad(format!("Unknown field '{k}'. Use q, or {}, and ref.", FIELDS.join(", ")))),
                        None => line(&|k| {
                            m.get(k).and_then(|x| match x {
                                Value::String(s) => Some(s.clone()),
                                Value::Number(n) => Some(n.to_string()),
                                _ => None,
                            })
                        }),
                    },
                    _ => Err(bad("Each item must be a string or an object.")),
                };
                let mut o = match one(&q) {
                    Ok(r) => json!({ "query": q.as_ref().ok(), "status": r.status, "result": r.results.first() }),
                    Err(e) => json!({ "status": "error", "message": e }),
                };
                if let Some(i) = v.get("ref") {
                    o["ref"] = i.clone();
                }
                o
            })
            .collect();
        Ok(Json(json!({ "results": r, "took_ms": ms(t) })).into_response())
    })
    .await
    .map_err(|_| Oops(StatusCode::INTERNAL_SERVER_ERROR, "internal", "The batch failed.".into()))?
}
fn word<T: serde::Serialize>(v: &T) -> String {
    json!(v).as_str().unwrap_or("").into()
}

/// Identifies the caller and applies the limit for callers without a key.
async fn gate(State(a): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, mut r: Request, next: Next) -> Response {
    let t = Instant::now();
    let h = r.headers();
    let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
    let key = get("authorization")
        .and_then(|v| v.split_once(' ').filter(|x| x.0.eq_ignore_ascii_case("bearer")).map(|x| x.1.trim().to_string()))
        .or_else(|| get("x-api-key"))
        .or_else(|| r.uri().query().and_then(|q| q.split('&').find_map(|p| p.strip_prefix("key=").map(str::to_string))));
    let keyed = match key {
        Some(k) if a.s.key(k.trim()) => true,
        Some(_) => return Oops(StatusCode::UNAUTHORIZED, "bad_key", "That API key is not valid, or was revoked.".into()).into_response(),
        None => false,
    };
    if !keyed {
        // Browsers set this header and other websites can't. A script can fake it, so the daily count is the real limit.
        let site = !a.set.open
            && r.method() == Method::GET
            && ["/search", "/suggest", "/reverse"].contains(&r.uri().path())
            && get("sec-fetch-site").as_deref() == Some("same-origin");
        if !a.set.open && !site {
            return Oops(StatusCode::UNAUTHORIZED, "key_required", "Send an API key. See /docs/keys.".into()).into_response();
        }
        // Only a proxy known to us may say who the caller is.
        let ip = if a.near(peer.ip()) {
            get("x-forwarded-for").and_then(|v| v.rsplit(',').next().and_then(|x| x.trim().parse().ok())).unwrap_or(peer.ip())
        } else {
            peer.ip()
        };
        // One IPv6 customer usually holds a whole /64.
        let ip = match ip {
            IpAddr::V6(v) => IpAddr::V6((u128::from(v) >> 64 << 64).into()),
            v => v,
        };
        let refused = {
            let mut m = a.limit.lock().unwrap();
            if m.len() > 50_000 {
                m.retain(|_, v| v.at.elapsed() < Duration::from_secs(60));
            }
            let v = m.entry(ip).or_insert(Use { left: BURST, at: t, day: t, site: 0 });
            v.left = (v.left + t.saturating_duration_since(v.at).as_secs_f64() * PER_SEC).min(BURST);
            v.at = t;
            let day = t.saturating_duration_since(v.day).as_secs();
            if day >= 86_400 {
                (v.day, v.site) = (t, 0);
            }
            if site && v.site >= SITE_DAY {
                Some((
                    86_400u64.saturating_sub(day),
                    "The daily limit for searches without a key has been reached. It resets tomorrow. API requests with a key are not affected.".into(),
                ))
            } else if v.left < 1.0 {
                Some((1, format!("Without a key the limit is {PER_SEC} requests a second. Wait a second and retry.")))
            } else {
                v.left -= 1.0;
                v.site += site as u32;
                None
            }
        };
        if let Some((secs, why)) = refused {
            let mut r = Oops(StatusCode::TOO_MANY_REQUESTS, "slow_down", why).into_response();
            r.headers_mut().insert("retry-after", HeaderValue::from(secs));
            return r;
        }
    }
    r.extensions_mut().insert(Keyed(keyed));
    let mut o = next.run(r).await;
    let us = t.elapsed().as_micros() as u64;
    a.n.fetch_add(1, Relaxed);
    a.us.fetch_add(us, Relaxed);
    if let Ok(v) = HeaderValue::from_str(&format!("total;dur={:.3}", us as f64 / 1000.0)) {
        o.headers_mut().insert("server-timing", v);
    }
    o
}

pub fn router(a: Arc<App>) -> Router {
    let api = Router::new()
        .route("/search", get(search))
        .route("/suggest", get(suggest))
        .route("/reverse", get(reverse))
        .route("/address/{id}", get(address))
        .route("/address/{id}/history", get(history))
        .route("/landmark/{kind}/{id}/history", get(landmark))
        .route("/recheck", post(recheck))
        .route("/changes", get(changes))
        .route("/releases", get(releases))
        .route("/suburbs", get(suburbs))
        .route("/batch", post(batch))
        .route("/feedback", post(feedback))
        .layer(DefaultBodyLimit::max(20 << 20))
        .fallback(|| async { Oops(StatusCode::NOT_FOUND, "no_such_endpoint", "No such endpoint.".into()) })
        .layer(middleware::from_fn_with_state(a.clone(), gate));
    let open = Router::new()
        .nest("/v1", api)
        .route(
            "/healthz",
            get(|State(a): S| async move { Json(json!({ "status": "ok", "data": a.e.d.meta.get(0), "addresses": a.e.current, "landmarks": a.e.places.as_ref().map(|p| p.spots.len()), "map": a.e.places.as_ref().map(|p| p.meta.get(0)), "faults": a.faults.lock().unwrap().values().collect::<Vec<_>>() })) }),
        )
        .route(
            "/metrics",
            get(|State(a): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, h: HeaderMap| async move {
                // For programs beside the server. A proxy adds the header, so visitors never see it.
                if !a.near(peer.ip()) || h.contains_key("x-forwarded-for") {
                    return StatusCode::NOT_FOUND.into_response();
                }
                format!("geoau_requests_total {}\ngeoau_request_seconds_sum {}\ngeoau_faults {}\n", a.n.load(Relaxed), a.us.load(Relaxed) as f64 / 1e6, a.faults.lock().unwrap().len()).into_response()
            }),
        )
        .route("/", get(|State(a): S| async move { a.site().page("") }))
        .route("/{*p}", get(|State(a): S, Path(p): Path<String>| async move { a.site().page(&p) }))
        .layer(tower_http::cors::CorsLayer::permissive());
    // No other website may use the administration pages.
    open.merge(crate::admin::router(&a).unwrap_or_default())
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(|e: Box<dyn std::any::Any + Send>| {
            let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("");
            tracing::error!("panic: {why}");
            Oops(StatusCode::INTERNAL_SERVER_ERROR, "internal", "This request failed. The failure was logged.".into()).into_response()
        }))
        .layer(middleware::map_response(|mut r: Response| async {
            let h = r.headers_mut();
            h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
            h.insert("x-frame-options", HeaderValue::from_static("DENY"));
            h.entry("referrer-policy").or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
            r
        }))
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(a)
}
/// Tells one version of the data files from another.
type Stamp = [Option<(u64, u64, i64, i64)>; 2];
fn stamp(f: &Files) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    [&f.data, &f.places].map(|p| std::fs::metadata(p).ok().map(|m| (m.ino(), m.size(), m.mtime(), m.mtime_nsec())))
}
const SOCKET: &str = "GEOAU_SOCKET";
/// The socket handed over by `again`, or a new one.
fn listen(at: SocketAddr) -> Result<std::net::TcpListener> {
    use std::os::fd::FromRawFd;
    let l =
        match std::env::var(SOCKET).ok().and_then(|x| x.split_once(' ').and_then(|(p, n)| Some((p.parse::<u32>().ok()?, n.parse().ok()?))))
        {
            // Safe: the process number shows that this same process left the socket open for itself.
            Some((p, n)) if p == std::process::id() => unsafe {
                libc::fcntl(n, libc::F_SETFD, libc::FD_CLOEXEC);
                std::net::TcpListener::from_raw_fd(n)
            },
            _ => std::net::TcpListener::bind(at).with_context(|| format!("listening on {at}"))?,
        };
    l.set_nonblocking(true)?;
    Ok(l)
}
/// Starts this program again in the same process, so that whatever runs it sees no change. The socket stays open:
/// calls made meanwhile wait for a moment and are not refused.
fn again(l: std::net::TcpListener) -> anyhow::Error {
    use std::os::{fd::IntoRawFd, unix::process::CommandExt};
    let n = l.into_raw_fd();
    unsafe { libc::fcntl(n, libc::F_SETFD, 0) };
    let exe = std::env::current_exe().unwrap_or_default();
    // Linux adds this when the program itself has been replaced.
    let exe = exe.to_string_lossy().trim_end_matches(" (deleted)").to_string();
    tracing::info!("starting again with the new data");
    anyhow::Error::from(
        std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(SOCKET, format!("{} {n}", std::process::id())).exec(),
    )
    .context("starting again")
}
async fn stopped() {
    let mut t = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    tokio::select! { _ = t.recv() => {} _ = tokio::signal::ctrl_c() => {} }
}
/// Returns once the files differ from `was`, are no longer being swapped, and can be read.
async fn changed(f: Files, was: Stamp) {
    let (mut last, mut bad) = (was, None);
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let now = stamp(&f);
        if now != was && now == last && bad != Some(now) {
            let g = f.clone();
            // Warming brings the new file into memory while the old one still answers.
            let r = tokio::task::spawn_blocking(move || {
                crate::full(&g.data, &g.places).map(|e| {
                    e.d.warm();
                })
            });
            match r.await.unwrap_or_else(|e| Err(e.into())) {
                Ok(()) => return,
                Err(e) => {
                    tracing::error!("the new data can't be used, so the server carries on as it was: {e:#}");
                    bad = Some(now);
                }
            }
        }
        last = now;
    }
}
/// Daily backups and map refreshes. Each looks at the files' ages, so a restart changes nothing.
fn upkeep(a: Arc<App>, f: Files) {
    const DAY: Duration = Duration::from_secs(86_400);
    let mut tried: Option<Instant> = None;
    loop {
        if let Some(d) = &a.set.backup_dir
            && crate::backup::age(d).is_none_or(|t| t > DAY)
        {
            let r = if d.is_dir() {
                crate::backup::run(&f, &d.to_string_lossy(), false, 14)
            } else {
                Err(anyhow::anyhow!("{} is not a folder", d.display()))
            };
            a.fault("backup", "The last backup failed.", r);
        }
        let due = a.set.refresh_days > 0 && crate::hydrate::age(&f).is_none_or(|t| t > DAY * a.set.refresh_days as u32);
        if due && tried.is_none_or(|t| t.elapsed() > DAY) {
            tried = Some(Instant::now());
            a.fault("map", "The last landmark refresh failed.", refresh(&f));
        }
        std::thread::sleep(Duration::from_secs(900));
    }
}
/// In a process of its own, at low priority, so that its memory is returned and searches come first.
fn refresh(f: &Files) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("/proc/self/exe");
    c.args(["hydrate", "--dir"]).arg(&f.dir).arg("--data").arg(&f.data).arg("--places").arg(&f.places).arg("--history").arg(&f.history);
    // Safe: setpriority is a plain system call, which is all that is allowed between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            Ok(())
        });
    }
    let r = c.status()?;
    anyhow::ensure!(r.success(), "hydrate stopped with {r}");
    Ok(())
}
impl App {
    fn fault(&self, task: &'static str, say: &'static str, r: Result<()>) {
        let mut m = self.faults.lock().unwrap();
        match r {
            Ok(()) => _ = m.remove(task),
            Err(e) => {
                tracing::error!("{say} {e:#}");
                m.insert(task, say);
            }
        }
    }
}
pub async fn run(f: Files, set: Settings) -> Result<()> {
    std::fs::create_dir_all(&f.dir)?;
    std::fs::create_dir_all(f.private())?;
    let was = stamp(&f);
    let keep = listen(set.listen)?;
    let l = tokio::net::TcpListener::from_std(keep.try_clone()?)?;
    let t = Instant::now();
    let e = match crate::full(&f.data, &f.places) {
        Ok(e) => e,
        Err(e) => {
            // Answer all the same, so that whoever set this up can see what is missing.
            tracing::warn!("waiting for data: {e:#}. Load it with: geoau hydrate --gnaf <G-NAF zip>");
            let no = || async { Oops(StatusCode::SERVICE_UNAVAILABLE, "no_data", "The server has no address data yet.".into()) };
            let stop = async move {
                tokio::select! { _ = stopped() => false, _ = changed(f, was) => true }
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            let end = async { _ = tx.send(stop.await) };
            axum::serve(l, Router::new().fallback(no)).with_graceful_shutdown(end).await?;
            return if rx.await? { Err(again(keep)) } else { Ok(()) };
        }
    };
    e.d.warm();
    tracing::info!("{} with {} addresses ready in {:.2}s", e.d.meta.get(0), e.current, t.elapsed().as_secs_f32());
    if let Some(p) = &e.places {
        p.warm();
        tracing::info!("{} landmarks, map of {}", p.spots.len(), p.meta.get(0));
    }
    // Kept until this process ends or starts again.
    let _lock = crate::backup::lock(&f)?;
    let s = Store::start(&f.db)?;
    let brand = crate::brand::load(&rusqlite::Connection::open(&f.db)?)?;
    let a = Arc::new(App::new(e, s, History::new(f.history.clone()), brand, set));
    let b = a.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if let Err(e) = b.reload() {
                tracing::warn!("reading keys and branding: {e}");
            }
        }
    });
    if a.set.refresh_days > 0 || a.set.backup_dir.is_some() {
        let (a, f) = (a.clone(), f.clone());
        std::thread::Builder::new().name("upkeep".into()).spawn(move || upkeep(a, f))?;
    }
    tracing::info!("listening on http://{}", a.set.listen);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (late, limit) = tokio::sync::oneshot::channel::<()>();
    let stop = async move {
        _ = tx.send(tokio::select! { _ = stopped() => false, _ = changed(f, was) => true });
        _ = late.send(());
    };
    let serve = axum::serve(l, router(a).into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(stop);
    // Calls in progress get 20 seconds to finish. One stuck caller must not keep the rest waiting.
    tokio::select! {
        r = async { serve.await } => r?,
        _ = async { _ = limit.await; tokio::time::sleep(Duration::from_secs(20)).await } => {}
    }
    // The last counts and searches are written within two seconds.
    tokio::time::sleep(Duration::from_millis(2100)).await;
    if rx.await? { Err(again(keep)) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_columns_join() {
        let is = |a: &str, s: &str, st: &str, p: &str, want: &str| assert_eq!(joined(a, s, st, p), want);
        is("12 Richmond Rd", "Richmond", "VIC", "3121", "12 Richmond Rd, Richmond, VIC, 3121");
        is("5 Salisbury St", "Uralla", "SA", "", "5 Salisbury St, Uralla, SA");
        is("3000 Albany Hwy", "Kelmscott", "WA", "6111", "3000 Albany Hwy, Kelmscott, WA, 6111");
        is("36 Collins St Melbourne VIC 3000", "Melbourne", "vic", "3000", "36 Collins St Melbourne VIC 3000");
        is("36 Collins St, Melbourne", "MELBOURNE", "Victoria", "3000", "36 Collins St, Melbourne, Victoria, 3000");
        is("36 Collins St", "", "", "", "36 Collins St");
    }
    #[test]
    fn proxy_ranges() {
        let has = |r: &str, ip: &str| r.parse::<Range>().unwrap().has(ip.parse().unwrap());
        assert!(has("10.89.0.0/16", "10.89.3.4") && !has("10.89.0.0/16", "10.90.0.1"));
        assert!(has("10.0.0.5", "10.0.0.5") && !has("10.0.0.5", "10.0.0.4"));
        assert!(has("0.0.0.0/0", "9.9.9.9") && !has("0.0.0.0/0", "::1"));
        assert!(has("fd00::/8", "fd12::1") && !has("fd00::/8", "fe80::1"));
        assert!("10.0.0.0/33".parse::<Range>().is_err() && "proxy".parse::<Range>().is_err());
    }
    #[test]
    fn old_excel_text() {
        assert_eq!(&*utf8(b"Caf\xe9 O\x92Brien"), "Café O’Brien".as_bytes());
        assert_eq!(&*utf8("Café".as_bytes()), "Café".as_bytes());
    }
}
