//! What changed between data releases. `compare` works out the differences between two data files and adds
//! them to one SQLite file; the API reads that file.
use crate::{build::release_id, file::*, search::*, text::PIDS};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 6] = ["added", "retired", "returned", "removed", "moved", "edited"];
/// Smaller shifts are rounding, not news.
const MOVED_M: f64 = 1.0;

struct Change {
    kind: &'static str,
    id: String,
    address: String,
    before: Value,
    after: Value,
    metres: Option<f64>,
    other: Option<String>,
}
fn state_of(a: &Addr) -> &'static str {
    PIDS[(a.flags & 15) as usize][2..].trim_end_matches('_')
}
fn name(e: &Engine) -> &'static str {
    e.d.meta.get(0)
}
fn release(e: &Engine) -> Result<String> {
    release_id(name(e)).with_context(|| format!("no month and year in the release name '{}'", name(e)))
}
/// The states a data file covers.
fn states(e: &Engine) -> Vec<&'static str> {
    // by_pid is sorted by state, so each state is one run.
    let d = &e.d;
    let p = |i: &u32| d.addrs[*i as usize].flags & 15;
    (0..PIDS.len() as u8)
        .filter(|s| d.by_pid.get(d.by_pid.partition_point(|i| p(i) < *s)).is_some_and(|i| p(i) == *s))
        .map(|s| PIDS[s as usize][2..].trim_end_matches('_'))
        .collect()
}
fn metres(a: &LatLon, b: &LatLon) -> f64 {
    let y = (a.lat - b.lat) * 111_195.0;
    let x = (a.lon - b.lon) * 111_195.0 * a.lat.to_radians().cos();
    x.hypot(y)
}
/// How one address differs. Both sides must have come from the same builder rules.
fn differ(id: String, old: Option<Place>, new: Option<Place>) -> Vec<Change> {
    let live = |p: &Option<Place>| p.as_ref().is_some_and(|p| !p.retired);
    let c = |kind, p: &Place| Change {
        kind,
        id: id.clone(),
        address: p.address.clone(),
        before: Value::Null,
        after: Value::Null,
        metres: None,
        other: p.replaced_by.as_ref().and_then(|r| r.id.clone()),
    };
    match (live(&old), live(&new)) {
        (false, false) => vec![],
        (false, true) => {
            let n = new.unwrap();
            vec![Change { after: json!({ "location": n.location }), ..c(if old.is_some() { "returned" } else { "added" }, &n) }]
        }
        (true, false) => {
            let o = old.unwrap();
            let kind = if new.is_some() { "retired" } else { "removed" };
            vec![Change { before: json!({ "location": o.location }), ..c(kind, new.as_ref().unwrap_or(&o)) }]
        }
        (true, true) => {
            let (o, n) = (old.unwrap(), new.unwrap());
            let mut v = vec![];
            let m = metres(&o.location, &n.location);
            if m > MOVED_M {
                v.push(Change {
                    before: json!({ "location": o.location, "accuracy": o.accuracy }),
                    after: json!({ "location": n.location, "accuracy": n.accuracy }),
                    metres: Some((m * 10.0).round() / 10.0),
                    ..c("moved", &n)
                });
            }
            let (mut b, mut a) = (Map::new(), Map::new());
            let (op, np) = (o.parcel.clone().unwrap_or_default(), n.parcel.clone().unwrap_or_default());
            let main = |p: &Place| p.main_address_id.clone().unwrap_or_default();
            let (om, nm) = (main(&o), main(&n));
            // A move reports these with it.
            let same = |p: &Place| if m > MOVED_M { String::new() } else { p.accuracy.to_string() };
            let (oa, na) = (same(&o), same(&n));
            for (k, x, y) in [
                ("address", &o.address, &n.address),
                ("building", &o.parts.building, &n.parts.building),
                ("lot", &o.parts.lot, &n.parts.lot),
                ("parcel", &op, &np),
                ("main_address_id", &om, &nm),
                ("accuracy", &oa, &na),
            ] {
                if x != y {
                    b.insert(k.into(), json!(x));
                    a.insert(k.into(), json!(y));
                }
            }
            if !a.is_empty() {
                v.push(Change { before: b.into(), after: a.into(), ..c("edited", &n) });
            }
            v
        }
    }
}

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS release(id TEXT PRIMARY KEY, name TEXT NOT NULL, compared_with TEXT NOT NULL, states TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS baseline(state TEXT PRIMARY KEY, release TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS change(n INTEGER PRIMARY KEY, release TEXT NOT NULL, type TEXT NOT NULL, state TEXT NOT NULL, id TEXT NOT NULL,
        address TEXT NOT NULL, before TEXT, after TEXT, distance_m REAL, other_id TEXT);
    CREATE INDEX IF NOT EXISTS change_id ON change(id);
    CREATE INDEX IF NOT EXISTS change_type ON change(type,state);";

/// Current addresses in each state.
fn current(e: &Engine) -> [usize; PIDS.len()] {
    let mut n = [0; PIDS.len()];
    e.d.addrs.iter().filter(|a| !a.retired()).for_each(|a| n[(a.flags & 15) as usize] += 1);
    n
}

/// The latest release recorded in a history file.
pub fn last(file: &Path) -> Result<Option<String>> {
    if !file.exists() {
        return Ok(None);
    }
    Ok(Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?.query_row("SELECT max(id) FROM release", [], |r| r.get(0))?)
}

/// `force` accepts a state that is gone or much smaller. A release loaded only in part looks just the same.
pub fn compare(old: &Engine, new: &Engine, file: &Path, force: bool) -> Result<()> {
    let (was, now) = (release(old)?, release(new)?);
    ensure!(was < now, "{was} is not earlier than {now}");
    ensure!(
        old.d.meta.len() > 2 && new.d.meta.len() > 2 && old.d.meta.get(2) == new.d.meta.get(2),
        "the two files were built by different versions of geoau; rebuild the older one first"
    );
    for (i, (a, b)) in current(old).into_iter().zip(current(new)).enumerate() {
        let s = PIDS[i][2..].trim_end_matches('_');
        ensure!(a == 0 || b > 0, "{s} is missing from {now}, so its changes could never be recorded. Load it and build again");
        ensure!(
            force || b as f64 >= a as f64 * 0.98,
            "{s} falls from {a} current addresses to {b}. Check that the release was loaded in full; if that is right, use --force"
        );
    }
    let mut c = Connection::open(file)?;
    c.execute_batch(SCHEMA)?;
    let last: Option<String> = c.query_row("SELECT max(id) FROM release", [], |r| r.get(0))?;
    if let Some(l) = &last {
        ensure!(*l != now, "{now} is already recorded");
        ensure!(*l == was, "the last release recorded is {l}, so compare with that one");
    }
    let covered = states(old);
    let place = |e: &Engine, id: &str| e.by_id(id).map(|i| e.address(i));
    let mut all: Vec<Change> = new
        .d
        .by_pid
        .par_iter()
        .filter(|i| covered.contains(&state_of(&new.d.addrs[**i as usize])))
        .flat_map_iter(|i| {
            let id = Engine::id_text(&new.d.addrs[*i as usize]);
            let mut v = differ(id.clone(), place(old, &id), Some(new.address(*i)));
            // A new record that is a new version of an older address.
            for x in v.iter_mut().filter(|x| x.kind == "added") {
                let w = new.versions(*i);
                let k = w.iter().position(|l| l.addr == *i).unwrap_or(0);
                x.other = (k > 0).then(|| Engine::id_text(&new.d.addrs[w[k - 1].addr as usize]));
            }
            v
        })
        .collect();
    all.par_extend(old.d.by_pid.par_iter().flat_map_iter(|i| {
        let id = Engine::id_text(&old.d.addrs[*i as usize]);
        if new.by_id(&id).is_some() { vec![] } else { differ(id, Some(old.address(*i)), None) }
    }));
    let t = c.transaction()?;
    for (e, r) in [(old, &was), (new, &now)] {
        for s in states(e) {
            t.execute("INSERT OR IGNORE INTO baseline VALUES(?,?)", params![s, r])?;
        }
    }
    t.execute("INSERT INTO release VALUES(?,?,?,?)", params![now, name(new), was, covered.join(" ")])?;
    let text = |v: &Value| (!v.is_null()).then(|| v.to_string());
    {
        let mut q =
            t.prepare("INSERT INTO change(release,type,state,id,address,before,after,distance_m,other_id) VALUES(?,?,?,?,?,?,?,?,?)")?;
        for x in &all {
            let s = x.id[2..5].trim_end_matches('_');
            q.execute(params![now, x.kind, s, x.id, x.address, text(&x.before), text(&x.after), x.metres, x.other])?;
        }
    }
    t.commit()?;
    println!("{was} to {now}, {}", covered.join(" "));
    for k in KINDS {
        println!("{:>10}  {k}", all.iter().filter(|x| x.kind == k).count());
    }
    Ok(())
}

pub struct Filter {
    pub since: String,
    pub state: Option<&'static str>,
    pub kinds: Vec<&'static str>,
    pub after: i64,
    pub limit: usize,
}
pub struct History(PathBuf);
const COLS: &str = "n,release,type,id,address,before,after,distance_m,other_id";
fn row(r: &rusqlite::Row) -> rusqlite::Result<(i64, Value)> {
    let kind: String = r.get(2)?;
    let mut o = json!({ "release": r.get::<_, String>(1)?, "type": kind, "id": r.get::<_, String>(3)?, "address": r.get::<_, String>(4)? });
    for (k, i) in [("before", 5), ("after", 6)] {
        if let Some(s) = r.get::<_, Option<String>>(i)? {
            o[k] = serde_json::from_str(&s).unwrap_or(Value::Null);
        }
    }
    if let Some(m) = r.get::<_, Option<f64>>(7)? {
        o["distance_m"] = json!(m);
    }
    if let Some(x) = r.get::<_, Option<String>>(8)? {
        o[if kind == "added" { "replaces" } else { "replaced_by" }] = json!(x);
    }
    Ok((r.get(0)?, o))
}
impl History {
    pub fn new(p: PathBuf) -> Self {
        Self(p)
    }
    /// None when nothing has been recorded yet. Opened for each request, so a new file is picked up at once.
    fn open(&self) -> Result<Option<Connection>> {
        if !self.0.exists() {
            return Ok(None);
        }
        Ok(Some(Connection::open_with_flags(&self.0, OpenFlags::SQLITE_OPEN_READ_ONLY)?))
    }
    /// The first release held for each state. Nothing is known about changes before it.
    fn baselines(&self, e: &Engine, c: Option<&Connection>) -> Result<Vec<(&'static str, String)>> {
        let now = release(e)?;
        states(e)
            .into_iter()
            .map(|s| {
                let r = match c {
                    Some(c) => c.query_row("SELECT max(release) FROM baseline WHERE state=?", [s], |r| r.get::<_, Option<String>>(0))?,
                    None => None,
                };
                Ok((s, r.unwrap_or_else(|| now.clone())))
            })
            .collect()
    }
    pub fn changes(&self, e: &Engine, f: &Filter) -> Result<Value> {
        let c = self.open()?;
        let missing: Map<String, Value> = self
            .baselines(e, c.as_ref())?
            .into_iter()
            .filter(|(s, r)| f.state.is_none_or(|x| x == *s) && *r > f.since)
            .map(|(s, r)| (s.into(), json!(r)))
            .collect();
        let mut v = vec![];
        if let Some(c) = &c {
            // Values here come from fixed lists, never from the caller.
            let kinds = f.kinds.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
            let sql = format!(
                "SELECT {COLS} FROM change WHERE n>?1 AND release>?2{}{} ORDER BY n LIMIT ?3",
                f.state.map(|s| format!(" AND state='{s}'")).unwrap_or_default(),
                if kinds.is_empty() { String::new() } else { format!(" AND type IN ({kinds})") }
            );
            v = c.prepare(&sql)?.query_map(params![f.after, f.since, f.limit as i64 + 1], row)?.collect::<Result<Vec<_>, _>>()?;
        }
        let more = v.len() > f.limit;
        v.truncate(f.limit);
        let next = v.last().filter(|_| more).map(|x| x.0);
        let mut o = json!({ "since": f.since, "to": release(e)?, "results": v.into_iter().map(|x| x.1).collect::<Vec<_>>(), "next": next });
        if !missing.is_empty() {
            o["recorded_from"] = missing.into();
        }
        Ok(o)
    }
    pub fn releases(&self, e: &Engine) -> Result<Value> {
        let c = self.open()?;
        let mut v = vec![];
        if let Some(c) = &c {
            let mut q = c.prepare("SELECT id,name,compared_with,states FROM release ORDER BY id DESC")?;
            let mut k = c.prepare("SELECT type,count(*) FROM change WHERE release=? GROUP BY 1")?;
            let mut r = q.query([])?;
            while let Some(r) = r.next()? {
                let id: String = r.get(0)?;
                let mut n: Map<String, Value> = KINDS.iter().map(|k| (k.to_string(), json!(0))).collect();
                for x in k.query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    let (t, x) = x?;
                    n.insert(t, json!(x));
                }
                let st: String = r.get(3)?;
                v.push(json!({ "id": id, "name": r.get::<_, String>(1)?, "compared_with": r.get::<_, String>(2)?, "states": st.split(' ').collect::<Vec<_>>(), "changes": n }));
            }
        }
        let from: Map<String, Value> = self.baselines(e, c.as_ref())?.into_iter().map(|(s, r)| (s.into(), json!(r))).collect();
        Ok(json!({ "current": { "id": release(e)?, "name": name(e), "addresses": e.current }, "recorded_from": from, "releases": v }))
    }
    /// Every version of one address, and each recorded change to it.
    pub fn address(&self, e: &Engine, id: &str) -> Result<Option<Value>> {
        let c = self.open()?;
        let i = e.by_id(id);
        let versions = i.map(|i| e.versions(i)).unwrap_or_default();
        let mut ids: Vec<String> = versions.iter().map(|l| Engine::id_text(&e.d.addrs[l.addr as usize])).collect();
        if ids.is_empty() {
            ids.push(id.into());
        }
        let mut v = vec![];
        if let Some(c) = &c {
            let mut q = c.prepare(&format!("SELECT {COLS} FROM change WHERE id=?"))?;
            for x in &ids {
                v.extend(q.query_map([x], row)?.collect::<Result<Vec<_>, _>>()?);
            }
            v.sort_by_key(|x| x.0);
        }
        if i.is_none() && v.is_empty() {
            return Ok(None);
        }
        let day = |d: u32| if d == 0 { Value::Null } else { json!(format!("{:04}-{:02}-{:02}", d / 10000, d / 100 % 100, d % 100)) };
        let ver: Vec<Value> = versions
            .iter()
            .map(|l| {
                let p = e.address(l.addr);
                let what: Vec<&str> = CHANGED.iter().enumerate().filter(|(k, _)| l.what >> k & 1 == 1).map(|x| x.1.1).collect();
                json!({ "id": p.id, "address": p.address, "from": day(l.from), "to": day(l.to), "changed": what })
            })
            .collect();
        let st = id.get(2..5).unwrap_or("").trim_end_matches('_');
        let from = self.baselines(e, c.as_ref())?.into_iter().find(|x| x.0 == st).map(|x| x.1);
        let now = i.map(|i| e.latest(i).unwrap_or(i)).map(|i| e.address(i));
        Ok(Some(json!({
            "id": id,
            "current": now.filter(|p| !p.retired),
            "versions": ver,
            "changes": v.into_iter().map(|x| x.1).collect::<Vec<_>>(),
            "recorded_from": from,
        })))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p(address: &str, lat: f64, retired: bool) -> Option<Place> {
        let mut p = Engine::blank("address", LatLon { lat, lon: 145.0 }, "property", Parts::default());
        p.address = address.into();
        p.retired = retired;
        Some(p)
    }
    fn kinds(a: Option<Place>, b: Option<Place>) -> Vec<&'static str> {
        differ("GAVIC000000001".into(), a, b).iter().map(|c| c.kind).collect()
    }
    #[test]
    fn names_each_kind_of_change() {
        let a = || p("1 A St", -37.0, false);
        assert!(kinds(a(), a()).is_empty());
        assert!(kinds(a(), p("1 A St", -37.000005, false)).is_empty()); // half a metre
        assert_eq!(kinds(None, a()), ["added"]);
        assert_eq!(kinds(a(), None), ["removed"]);
        assert_eq!(kinds(a(), p("1 A St", -37.0, true)), ["retired"]);
        assert_eq!(kinds(p("1 A St", -37.0, true), a()), ["returned"]);
        assert!(kinds(None, p("1 A St", -37.0, true)).is_empty());
        assert_eq!(kinds(a(), p("1 B St", -37.001, false)), ["moved", "edited"]);
        let m = differ(String::new(), a(), p("1 A St", -37.001, false))[0].metres.unwrap();
        assert!((m - 111.2).abs() < 0.1, "{m}");
    }
    #[test]
    fn reads_release_names() {
        assert_eq!(release_id("G-NAF November 2026").as_deref(), Some("2026-11"));
        assert_eq!(release_id("Aug 2026 (VIC)").as_deref(), Some("2026-08"));
        assert_eq!(release_id("latest"), None);
    }
}
