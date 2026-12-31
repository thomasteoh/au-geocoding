//! What changed between data releases. `compare` works out the differences between two data files and adds
//! them to one SQLite file; the API reads that file.
use crate::{
    build::release_id,
    file::*,
    places::{Places, words},
    search::*,
    text::{PIDS, STATES, norm},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 6] = ["added", "retired", "returned", "removed", "moved", "edited"];
/// Smaller shifts are rounding, not news.
const MOVED_M: f64 = 1.0;

pub struct Change {
    pub kind: &'static str,
    id: String,
    address: String,
    before: Value,
    after: Value,
    metres: Option<f64>,
    pub other: Option<String>,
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
pub fn metres(a: &LatLon, b: &LatLon) -> f64 {
    let y = (a.lat - b.lat) * 111_195.0;
    let x = (a.lon - b.lon) * 111_195.0 * a.lat.to_radians().cos();
    x.hypot(y)
}
/// How one address differs. Both sides must have come from the same builder rules.
pub fn differ(id: String, old: Option<Place>, new: Option<Place>) -> Vec<Change> {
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
            let mut b = json!({ "location": o.location, "accuracy": o.accuracy });
            for (k, v) in [("building", &o.parts.building), ("parcel", o.parcel.as_ref().unwrap_or(&String::new()))] {
                if !v.is_empty() {
                    b[k] = json!(v);
                }
            }
            vec![Change { before: b, ..c(kind, new.as_ref().unwrap_or(&o)) }]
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

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS release(id TEXT PRIMARY KEY, name TEXT NOT NULL, compared_with TEXT NOT NULL, states TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS baseline(state TEXT PRIMARY KEY, release TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS change(n INTEGER PRIMARY KEY, release TEXT NOT NULL, type TEXT NOT NULL, state TEXT NOT NULL, id TEXT NOT NULL,
        address TEXT NOT NULL, before TEXT, after TEXT, distance_m REAL, other_id TEXT);
    CREATE INDEX IF NOT EXISTS change_id ON change(id);
    CREATE TABLE IF NOT EXISTS tally(release TEXT NOT NULL, type TEXT NOT NULL, n INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS map(id TEXT PRIMARY KEY, compared_with TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS place_change(n INTEGER PRIMARY KEY, map TEXT NOT NULL, type TEXT NOT NULL, state TEXT NOT NULL, id TEXT NOT NULL,
        address TEXT NOT NULL, before TEXT, after TEXT, distance_m REAL, other_id TEXT);
    CREATE INDEX IF NOT EXISTS place_change_id ON place_change(id);
    CREATE INDEX IF NOT EXISTS place_change_other ON place_change(other_id) WHERE other_id IS NOT NULL;";

/// Writes changes.
pub struct Put<'a>(rusqlite::Statement<'a>);
impl<'a> Put<'a> {
    pub fn new(c: &'a Connection) -> Result<Self> {
        Ok(Self(c.prepare("INSERT INTO change(release,type,state,id,address,before,after,distance_m,other_id) VALUES(?,?,?,?,?,?,?,?,?)")?))
    }
    pub fn add(&mut self, release: &str, x: &Change) -> Result<()> {
        let text = |v: &Value| (!v.is_null()).then(|| v.to_string());
        let s = x.id[2..5].trim_end_matches('_');
        self.0.execute(params![release, x.kind, s, x.id, x.address, text(&x.before), text(&x.after), x.metres, x.other])?;
        Ok(())
    }
}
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
    {
        let mut q = Put::new(&t)?;
        for x in &all {
            q.add(&now, x)?;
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
    pub after: Option<i64>,
    pub landmarks: bool,
    pub limit: usize,
}
pub struct History(PathBuf);
/// Where the count of rows in past.db starts, so that all of them come before those of history.db.
pub const PAST: i64 = -1_000_000_000;
const TABLES: [(&str, &str); 6] = [
    ("change", "n,release,type,state,id,address,before,after,distance_m,other_id"),
    ("place_change", "n,map,type,state,id,address,before,after,distance_m,other_id"),
    ("map", "id,compared_with"),
    ("baseline", "state,release"),
    ("release", "id,name,compared_with,states"),
    ("tally", "release,type,n"),
];
const PCOLS: &str = "n,map,type,id,address,before,after,distance_m,other_id";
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
/// The same for a landmark. An id it had before is in `before` already.
fn place_row(r: &rusqlite::Row) -> rusqlite::Result<(i64, Value)> {
    let (n, mut v) = row(r)?;
    let o = v.as_object_mut().unwrap();
    let day = o.remove("release").unwrap_or_default();
    o.insert("map".into(), day);
    o.remove("replaced_by");
    o.remove("replaces");
    Ok((n, v))
}
impl History {
    pub fn new(p: PathBuf) -> Self {
        Self(p)
    }
    /// None when nothing has been recorded yet. Opened for each request, so a new file is picked up at once.
    /// `past.db` holds what came before the first release this server was given. Its rows count up to zero, so all
    /// changes are in order.
    fn open(&self) -> Result<Option<Connection>> {
        let past = self.0.with_file_name("past.db"); // as Files::past
        let has = [self.0.exists(), past.exists()];
        if has == [false, false] {
            return Ok(None);
        }
        let c = Connection::open_in_memory()?;
        for (n, p, h) in [("cur", &self.0, has[0]), ("past", &past, has[1])] {
            if h {
                c.execute(
                    &format!("ATTACH ? AS {n}"),
                    [format!("file:{}?mode=ro", p.display().to_string().replace('%', "%25").replace('?', "%3f").replace('#', "%23"))],
                )?;
            } else {
                c.execute_batch(&format!("ATTACH ':memory:' AS {n};"))?;
            }
            // A file written by an earlier version lacks the newer tables, and is open for reading only.
            for (t, cols) in TABLES {
                let there = c.query_row(&format!("SELECT count(*) FROM {n}.sqlite_master WHERE name=?"), [t], |r| r.get::<_, i64>(0))? > 0;
                let from = if there {
                    format!("SELECT {cols} FROM {n}.{t}")
                } else {
                    format!("SELECT {} WHERE 0", cols.split(',').map(|c| format!("NULL AS {c}")).collect::<Vec<_>>().join(","))
                };
                c.execute_batch(&format!("CREATE TEMP VIEW {n}_{t} AS {from};"))?;
            }
        }
        c.execute_batch(
            "CREATE TEMP VIEW change AS SELECT * FROM past_change UNION ALL SELECT * FROM cur_change;
            CREATE TEMP VIEW place_change AS SELECT * FROM past_place_change UNION ALL SELECT * FROM cur_place_change;
            CREATE TEMP VIEW map AS SELECT * FROM past_map UNION SELECT * FROM cur_map;
            CREATE TEMP VIEW baseline AS SELECT state,min(release) AS release FROM (SELECT * FROM past_baseline UNION ALL SELECT * FROM cur_baseline) GROUP BY 1;
            CREATE TEMP VIEW release AS SELECT id,name,compared_with,group_concat(states,' ') AS states
                FROM (SELECT * FROM past_release UNION ALL SELECT * FROM cur_release) GROUP BY id;"
        )?;
        Ok(Some(c))
    }
    /// The first release held for each state. Nothing is known about changes before it.
    fn baselines(&self, e: &Engine, c: Option<&Connection>) -> Result<Vec<(&'static str, String)>> {
        let now = release(e)?;
        states(e)
            .into_iter()
            .map(|s| {
                let r = match c {
                    Some(c) => c.query_row("SELECT min(release) FROM baseline WHERE state=?", [s], |r| r.get::<_, Option<String>>(0))?,
                    None => None,
                };
                Ok((s, r.unwrap_or_else(|| now.clone())))
            })
            .collect()
    }
    pub fn changes(&self, e: &Engine, f: &Filter) -> Result<Value> {
        let c = self.open()?;
        let missing: Map<String, Value> = if f.landmarks {
            Map::new()
        } else {
            self.baselines(e, c.as_ref())?
                .into_iter()
                .filter(|(s, r)| f.state.is_none_or(|x| x == *s) && *r > f.since)
                .map(|(s, r)| (s.into(), json!(r)))
                .collect()
        };
        let mut v = vec![];
        if let Some(c) = &c {
            // Values here come from fixed lists, never from the caller.
            let kinds = f.kinds.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
            let (table, cols, when) = if f.landmarks { ("place_change", PCOLS, "map") } else { ("change", COLS, "release") };
            let mut more = String::new();
            if let Some(s) = f.state {
                more += &format!(" AND state='{s}'");
            }
            if !kinds.is_empty() {
                more += &format!(" AND type IN ({kinds})");
            }
            // One table after the other: together they would be sorted first.
            for t in ["past", "cur"] {
                let left = f.limit + 1 - v.len();
                if left == 0 {
                    break;
                }
                // Rows are in order of release, so the first one wanted is found by halving.
                let (a, b): (i64, i64) = c.query_row(
                    &format!("SELECT coalesce((SELECT min(n) FROM {t}_{table}),0),coalesce((SELECT max(n) FROM {t}_{table}),-1)"),
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let (mut a, mut b) = (a, b + 1);
                let mut q = c.prepare(&format!("SELECT {when} FROM {t}_{table} WHERE n>=? ORDER BY n LIMIT 1"))?;
                while a < b {
                    let m = a + (b - a) / 2;
                    let r: Option<String> = q.query_row([m], |r| r.get(0)).optional()?;
                    if r.is_some_and(|r| r <= f.since) { a = m + 1 } else { b = m }
                }
                let from = f.after.map_or(a, |x| a.max(x + PAST + 1));
                let sql = format!("SELECT {cols} FROM {t}_{table} WHERE n>=?1 AND {when}>?2{more} ORDER BY n LIMIT ?3");
                v.extend(
                    c.prepare(&sql)?
                        .query_map(params![from, f.since, left as i64], if f.landmarks { place_row } else { row })?
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
        }
        let more = v.len() > f.limit;
        v.truncate(f.limit);
        let next = v.last().filter(|_| more).map(|x| x.0 - PAST);
        let to = if f.landmarks { json!(e.places.as_ref().and_then(|p| map_day(p.meta.get(0)))) } else { json!(release(e)?) };
        let mut o = json!({ "since": f.since, "to": to, "results": v.into_iter().map(|x| x.1).collect::<Vec<_>>(), "next": next });
        if !missing.is_empty() {
            o["recorded_from"] = missing.into();
        } else if let Some(m) = c.as_ref().filter(|_| f.landmarks).map(first_map).transpose()?.flatten().filter(|m| *m > f.since) {
            o["recorded_from"] = json!(m);
        }
        Ok(o)
    }
    pub fn releases(&self, e: &Engine) -> Result<Value> {
        let c = self.open()?;
        let mut v = vec![];
        if let Some(c) = &c {
            let mut q = c.prepare("SELECT id,name,compared_with,states FROM release ORDER BY id DESC")?;
            let mut k = c.prepare(
                "SELECT type,n FROM past_tally WHERE release=?1 UNION ALL SELECT type,count(*) FROM cur_change WHERE release=?1 GROUP BY 1",
            )?;
            let mut r = q.query([])?;
            while let Some(r) = r.next()? {
                let id: String = r.get(0)?;
                let mut n: Map<String, Value> = KINDS.iter().map(|k| (k.to_string(), json!(0))).collect();
                for x in k.query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    let (t, x) = x?;
                    let was = n.get(&t).and_then(Value::as_i64).unwrap_or(0);
                    n.insert(t, json!(was + x));
                }
                let st: String = r.get(3)?;
                v.push(json!({ "id": id, "name": r.get::<_, String>(1)?, "compared_with": r.get::<_, String>(2)?, "states": st.split(' ').collect::<Vec<_>>(), "changes": n }));
            }
        }
        let from: Map<String, Value> = self.baselines(e, c.as_ref())?.into_iter().map(|(s, r)| (s.into(), json!(r))).collect();
        let maps: Vec<Value> = match &c {
            Some(c) => c
                .prepare("SELECT id,compared_with FROM map ORDER BY id DESC")?
                .query_map([], |r| Ok(json!({ "date": r.get::<_, String>(0)?, "compared_with": r.get::<_, String>(1)? })))?
                .collect::<Result<_, _>>()?,
            None => vec![],
        };
        Ok(
            json!({ "current": { "id": release(e)?, "name": name(e), "addresses": e.current }, "recorded_from": from, "releases": v, "maps": maps }),
        )
    }
    /// One address as it was in a release, worked out by undoing every later change. The outer None means nobody knows the id.
    /// The inner error says why the question can't be answered.
    pub fn at(&self, e: &Engine, id: &str, at: &str) -> Result<Option<Result<Value, String>>> {
        let c = self.open()?;
        let from = self.baselines(e, c.as_ref())?;
        self.at_in(e, c.as_ref(), &from, id, at)
    }
    fn at_in(
        &self,
        e: &Engine,
        c: Option<&Connection>,
        from: &[(&str, String)],
        id: &str,
        at: &str,
    ) -> Result<Option<Result<Value, String>>> {
        let i = e.by_id(id);
        let rows = match &c {
            Some(c) => c
                .prepare_cached(&format!("SELECT {COLS} FROM past_change WHERE id=?1 UNION ALL SELECT {COLS} FROM cur_change WHERE id=?1"))?
                .query_map([id], row)?
                .collect::<Result<Vec<_>, _>>()?,
            None => vec![],
        };
        if i.is_none() && rows.is_empty() {
            return Ok(None);
        }
        let now = release(e)?;
        let st = id.get(2..5).unwrap_or("").trim_end_matches('_');
        let from = from.iter().find(|x| x.0 == st).map_or(now.clone(), |x| x.1.clone());
        if at < from.as_str() {
            return Ok(Some(Err(format!("Records for {st} start with the release of {from}."))));
        }
        let mut s = i.map(|i| e.address(i)).filter(|p| !p.retired).map(|p| {
            json!({ "address": p.address, "location": p.location, "accuracy": p.accuracy, "building": p.parts.building, "lot": p.parts.lot, "parcel": p.parcel.unwrap_or_default(), "main_address_id": p.main_address_id.unwrap_or_default() })
        });
        let day = |r: &Value| r["release"].as_str().is_some_and(|r| r > at);
        for (_, x) in rows.iter().rev().filter(|x| day(&x.1)) {
            match x["type"].as_str().unwrap_or("") {
                "added" | "returned" => s = None,
                "retired" | "removed" => {
                    let mut o = x["before"].clone();
                    o["address"] = x["address"].clone();
                    s = Some(o);
                }
                _ => {
                    if let (Some(s), Some(b)) = (&mut s, x["before"].as_object()) {
                        b.iter().for_each(|(k, v)| s[k] = v.clone());
                    }
                }
            }
        }
        // Which release was the latest then.
        let used = match &c {
            Some(c) => c
                .prepare_cached(
                    "SELECT max(r) FROM (SELECT max(id) r FROM release WHERE id<=?1 UNION ALL SELECT min(release) FROM baseline)",
                )?
                .query_row([at], |r| r.get::<_, Option<String>>(0))?,
            None => None,
        };
        let mut o = json!({ "id": id, "at": at, "release": used.unwrap_or(now), "listed": s.is_some() });
        if let Some(Value::Object(s)) = s {
            o.as_object_mut().unwrap().extend(s.into_iter().filter(|(_, v)| v.as_str() != Some("")));
        }
        Ok(Some(Ok(o)))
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
            let mut q =
                c.prepare(&format!("SELECT {COLS} FROM past_change WHERE id=?1 UNION ALL SELECT {COLS} FROM cur_change WHERE id=?1"))?;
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

/// "28 December 2026" as "2026-12-28".
pub fn map_day(s: &str) -> Option<String> {
    let mut w = s.split(' ');
    let (d, m, y) = (w.next()?.parse::<u32>().ok()?, w.next()?, w.next()?.parse::<u32>().ok()?);
    Some(format!("{}-{d:02}", release_id(&format!("{m} {y}"))?))
}
fn first_map(c: &Connection) -> Result<Option<String>> {
    Ok(c.query_row("SELECT min(compared_with) FROM map", [], |r| r.get(0))?)
}
pub fn osm_id(osm: u64) -> String {
    format!("{}/{}", ["node", "way", "relation", ""][(osm & 3) as usize], osm >> 2)
}
/// "node/123" as the number places carry.
pub fn osm_of(id: &str) -> Option<u64> {
    let (k, n) = id.split_once('/')?;
    let k = ["node", "way", "relation"].iter().position(|x| *x == k)? as u64;
    n.parse::<u64>().ok().filter(|n| *n < 1 << 60).map(|n| n << 2 | k)
}
/// Records how the landmarks taken from the map differ between two maps. Those added from other data stay the same.
/// `first` is where the count of rows starts in an empty file.
pub fn compare_places(old: &Places, new: &Places, file: &Path, first: i64) -> Result<()> {
    let day = |p: &Places| map_day(p.meta.get(0)).with_context(|| format!("no date in '{}'", p.meta.get(0)));
    let (was, now) = (day(old)?, day(new)?);
    if was == now {
        return Ok(());
    }
    ensure!(was < now, "the map of {was} is not older than that of {now}");
    let mut c = Connection::open(file)?;
    c.execute_batch(SCHEMA)?;
    if let Some(l) = c.query_row("SELECT max(id) FROM map", [], |r| r.get::<_, Option<String>>(0))? {
        ensure!(l <= was, "landmarks are recorded up to {l}, which is after {was}");
    }
    let ids = |p: &Places| -> FxHashMap<u64, u32> {
        p.spots.iter().enumerate().filter(|(_, s)| s.osm & 3 < 3).map(|(i, s)| (s.osm, i as u32)).collect()
    };
    let (a, b) = (ids(old), ids(new));
    let at = |s: &crate::places::Spot| LatLon { lat: s.lat as f64 / 1e7, lon: s.lon as f64 / 1e7 };
    let line = |p: &Places, i: u32| {
        let s = &p.spots[i as usize];
        let pc = if s.pc > 0 { format!(" {:04}", s.pc) } else { String::new() };
        format!("{}, {} {}{pc}", p.names.get(s.name), p.subs.get(s.suburb), STATES[s.state as usize])
    };
    let key = |p: &Places, i: u32| words(p.names.get(p.spots[i as usize].name)).join(" ");
    let mut gone: Vec<u32> = a.iter().filter(|x| !b.contains_key(x.0)).map(|x| *x.1).collect();
    let mut came: Vec<u32> = b.iter().filter(|x| !a.contains_key(x.0)).map(|x| *x.1).collect();
    gone.sort_unstable();
    came.sort_unstable();
    // Drawn again as another shape: the same name in the same spot.
    let mut by: FxHashMap<String, Vec<u32>> = FxHashMap::default();
    came.iter().for_each(|i| by.entry(key(new, *i)).or_default().push(*i));
    let mut pairs: Vec<(u32, u32)> = a.iter().filter_map(|(k, i)| Some((*i, *b.get(k)?))).collect();
    let mut taken: FxHashSet<u32> = FxHashSet::default();
    gone.retain(|i| {
        let s = &old.spots[*i as usize];
        let near = |j: &&u32| {
            let t = &new.spots[**j as usize];
            metres(&at(s), &at(t)) < 150.0 + s.reach.max(t.reach) as f64
        };
        let j = by.get(&key(old, *i)).and_then(|v| v.iter().filter(|j| !taken.contains(j)).find(near)).copied();
        if let Some(j) = j {
            taken.insert(j);
            pairs.push((*i, j));
        }
        j.is_none()
    });
    came.retain(|j| !taken.contains(j));
    pairs.sort_unstable();
    let t = c.transaction()?;
    let mut n = [0; 4];
    {
        let mut q =
            t.prepare("INSERT INTO place_change VALUES((SELECT coalesce(max(n)+1,?10) FROM place_change),?1,?2,?3,?4,?5,?6,?7,?8,?9)")?;
        let mut put = |k: usize, p: &Places, i: u32, b: Value, a: Value, m: Option<f64>, other: Option<String>| -> Result<()> {
            let s = &p.spots[i as usize];
            let text = |v: &Value| (!v.is_null()).then(|| v.to_string());
            n[k] += 1;
            let kind = ["added", "removed", "moved", "edited"][k];
            q.execute(params![now, kind, STATES[s.state as usize], osm_id(s.osm), line(p, i), text(&b), text(&a), m, other, first])?;
            Ok(())
        };
        let what =
            |p: &Places, i: u32| json!({ "location": at(&p.spots[i as usize]), "category": p.kinds.get(p.spots[i as usize].kind as u32) });
        for i in gone {
            put(1, old, i, what(old, i), Value::Null, None, None)?;
        }
        for j in came {
            put(0, new, j, Value::Null, what(new, j), None, None)?;
        }
        for (i, j) in pairs {
            let (s, r) = (&old.spots[i as usize], &new.spots[j as usize]);
            let other = (s.osm != r.osm).then(|| osm_id(s.osm));
            let m = metres(&at(s), &at(r));
            // The middle of an outline shifts when it is drawn better.
            if m > 50.0 + s.reach.max(r.reach) as f64 {
                put(2, new, j, json!({ "location": at(s) }), json!({ "location": at(r) }), Some(m.round()), other.clone())?;
            }
            let (mut b, mut a) = (Map::new(), Map::new());
            for (k, x, y) in [
                ("name", old.names.get(s.name), new.names.get(r.name)),
                ("category", old.kinds.get(s.kind as u32), new.kinds.get(r.kind as u32)),
            ] {
                if x != y {
                    b.insert(k.into(), json!(x));
                    a.insert(k.into(), json!(y));
                }
            }
            if let Some(o) = &other {
                b.insert("osm_id".into(), json!(o));
                a.insert("osm_id".into(), json!(osm_id(r.osm)));
            }
            if !a.is_empty() {
                put(3, new, j, b.into(), a.into(), None, other)?;
            }
        }
    }
    t.execute("INSERT INTO map VALUES(?,?)", params![now, was])?;
    t.commit()?;
    println!("Landmarks, {was} to {now}: {} added, {} removed, {} moved, {} edited", n[0], n[1], n[2], n[3]);
    Ok(())
}

/// A match a caller stored earlier.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stored {
    pub id: String,
    pub address: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub since: Option<String>,
}
impl History {
    /// Every recorded change to one landmark, under each id it has had.
    pub fn landmark(&self, e: &Engine, id: &str) -> Result<Option<Value>> {
        let c = self.open()?;
        let pl = e.places.as_ref();
        let (mut ids, mut rows) = (vec![id.to_string()], vec![]);
        let mut seen: FxHashSet<i64> = FxHashSet::default();
        if let Some(c) = &c {
            let mut k = 0;
            while k < ids.len().min(50) {
                let x = ids[k].clone();
                for t in ["past", "cur"] {
                    let v = c
                        .prepare(&format!(
                            "SELECT {PCOLS} FROM {t}_place_change WHERE id=?1 UNION SELECT {PCOLS} FROM {t}_place_change WHERE other_id=?1"
                        ))?
                        .query_map([&x], |r| Ok((place_row(r)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(8)?)))?
                        .collect::<Result<Vec<_>, _>>()?;
                    for (r, a, b) in v {
                        for i in [Some(a), b].into_iter().flatten() {
                            if !ids.contains(&i) {
                                ids.push(i);
                            }
                        }
                        if seen.insert(r.0) {
                            rows.push(r);
                        }
                    }
                }
                k += 1;
            }
        }
        rows.sort_by_key(|x| x.0);
        let now = pl.and_then(|pl| ids.iter().filter_map(|i| osm_of(i)).find_map(|o| pl.by_osm(o)).map(|i| e.spot(pl, i)));
        if now.is_none() && rows.is_empty() {
            return Ok(None);
        }
        let from = c.as_ref().map(first_map).transpose()?.flatten();
        Ok(Some(json!({ "id": id, "current": now, "changes": rows.into_iter().map(|x| x.1).collect::<Vec<_>>(), "recorded_from": from })))
    }
    /// What has become of matches stored earlier.
    pub fn recheck(&self, e: &Engine, v: &[Stored]) -> Result<Vec<Value>> {
        let c = self.open()?;
        let from = self.baselines(e, c.as_ref())?;
        v.iter().map(|s| self.recheck_one(e, c.as_ref(), &from, s)).collect()
    }
    fn same_text(&self, e: &Engine, a: &str) -> Option<Place> {
        let p = e.addresses(a, 1).0.results.into_iter().next()?;
        (p.kind == "address" && !p.retired && norm(&p.address) == norm(a)).then(|| Place {
            confidence: None,
            matched: None,
            notes: vec![],
            ..p
        })
    }
    fn recheck_one(&self, e: &Engine, c: Option<&Connection>, from: &[(&str, String)], s: &Stored) -> Result<Value> {
        let id = s.id.trim();
        let mut was = (s.address.clone(), s.lat.zip(s.lon).map(|(lat, lon)| LatLon { lat, lon }));
        let mut note = None;
        let (now, gone) = if let Some(o) = osm_of(id) {
            let pl = e.places.as_ref();
            match pl.and_then(|pl| pl.by_osm(o).map(|i| e.spot(pl, i))) {
                Some(p) => (Some(p), None),
                None => match self.landmark(e, id)? {
                    None => return Ok(json!({ "id": id, "status": "unknown", "current": null })),
                    Some(v) if v["current"].is_null() => (None, Some("removed")),
                    Some(v) => {
                        return Ok(json!({ "id": id, "status": "replaced", "changed": ["id"], "current": v["current"] }));
                    }
                },
            }
        } else {
            let id = id.to_ascii_uppercase();
            if let Some(d) = &s.since {
                match self.at_in(e, c, from, &id, d)? {
                    None => return Ok(json!({ "id": id, "status": "unknown", "current": null })),
                    Some(Err(x)) => note = Some(x),
                    Some(Ok(x)) => {
                        let f = |k: &str| x["location"][k].as_f64();
                        was = (
                            was.0.or(x["address"].as_str().map(String::from)),
                            was.1.or(f("lat").zip(f("lon")).map(|(lat, lon)| LatLon { lat, lon })),
                        );
                    }
                }
            }
            match e.by_id(&id).map(|i| (i, e.address(i))) {
                Some((_, p)) if !p.retired => (Some(p), None),
                Some((_, p)) => match p.replaced_by {
                    Some(n) => (Some(*n), Some("replaced")),
                    // Often the same address has been given a new id without a link from the old one.
                    None => match self.same_text(e, &p.address) {
                        Some(n) => (Some(n), Some("replaced")),
                        None => (None, Some("retired")),
                    },
                },
                None => {
                    let known = match c {
                        Some(c) => c
                            .prepare_cached("SELECT 1 FROM past_change WHERE id=?1 UNION ALL SELECT 1 FROM cur_change WHERE id=?1 LIMIT 1")?
                            .exists([&id])?,
                        None => false,
                    };
                    (None, Some(if known { "removed" } else { "unknown" }))
                }
            }
        };
        let mut o = json!({ "id": s.id, "status": gone.unwrap_or("same") });
        if let Some(p) = &now {
            let mut ch = vec![];
            if gone == Some("replaced") {
                ch.push("id");
            }
            if was.0.as_ref().is_some_and(|a| norm(a) != norm(&p.address)) {
                ch.push("address");
            }
            if let Some(l) = &was.1 {
                let m = metres(l, &p.location);
                if m > MOVED_M {
                    ch.push("location");
                    o["distance_m"] = json!((m * 10.0).round() / 10.0);
                }
            }
            if gone.is_none() && !ch.is_empty() {
                o["status"] = json!("changed");
            }
            o["changed"] = json!(ch);
        }
        if let Some(n) = note {
            o["note"] = json!(n);
        }
        o["current"] = json!(now);
        Ok(o)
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
