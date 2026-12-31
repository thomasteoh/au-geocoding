//! What the service remembers: API keys, daily counts, and searches it had trouble with.
//! Searches are stored without the caller's address or key, and deleted after 90 days.
use anyhow::Result;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        RwLock,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

pub const KEEP_DAYS: u32 = 90;
pub enum Event {
    Count { endpoint: &'static str, outcome: &'static str },
    Hard { query: String, reason: &'static str, answer: String },
    Feedback { query: String, expected: String, comment: String },
}
pub struct Store {
    pub tx: SyncSender<Event>,
    keys: RwLock<HashMap<[u8; 32], String>>,
    pub path: PathBuf,
}

pub fn open(p: &Path) -> Result<Connection> {
    let c = Connection::open(p)?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
        CREATE TABLE IF NOT EXISTS key(hash BLOB PRIMARY KEY, name TEXT NOT NULL UNIQUE, created TEXT NOT NULL DEFAULT (date('now')), revoked TEXT);
        CREATE TABLE IF NOT EXISTS count(day TEXT, endpoint TEXT, outcome TEXT, n INTEGER NOT NULL, PRIMARY KEY(day,endpoint,outcome)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS hard(query TEXT PRIMARY KEY, reason TEXT NOT NULL, answer TEXT NOT NULL, n INTEGER NOT NULL, first TEXT NOT NULL, last TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS hard_n ON hard(n DESC);
        CREATE TABLE IF NOT EXISTS feedback(id INTEGER PRIMARY KEY, day TEXT NOT NULL DEFAULT (date('now')), query TEXT NOT NULL, expected TEXT NOT NULL, comment TEXT NOT NULL);")?;
    crate::admin::tables(&c)?;
    crate::brand::tables(&c)?;
    Ok(c)
}
fn hash(k: &str) -> [u8; 32] {
    Sha256::digest(k.as_bytes()).into()
}
/// 24 random bytes as text.
pub fn random() -> Result<String> {
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}
/// False when there is no active key of that name.
pub fn revoke(c: &Connection, name: &str) -> Result<bool> {
    Ok(c.execute("UPDATE key SET revoked=date('now') WHERE name=? AND revoked IS NULL", [name])? == 1)
}
pub fn add_key(c: &Connection, name: &str) -> Result<String> {
    let k = format!("geoau_{}", random()?);
    c.execute("INSERT INTO key(hash,name) VALUES(?,?)", params![hash(&k), name])?;
    Ok(k)
}
impl Store {
    pub fn start(p: &Path) -> Result<Self> {
        let c = open(p)?;
        let (tx, rx) = sync_channel(20_000);
        let s = Self { tx, keys: Default::default(), path: p.into() };
        s.reload()?;
        std::thread::Builder::new().name("store".into()).spawn(move || run(c, rx))?;
        Ok(s)
    }
    /// Rereads keys, so a revoked key stops working within seconds.
    pub fn reload(&self) -> Result<()> {
        let c = Connection::open(&self.path)?;
        let mut q = c.prepare("SELECT hash,name FROM key WHERE revoked IS NULL")?;
        let m = q.query_map([], |r| Ok((r.get::<_, [u8; 32]>(0)?, r.get(1)?)))?.collect::<Result<HashMap<_, _>, _>>()?;
        *self.keys.write().unwrap() = m;
        Ok(())
    }
    pub fn key(&self, k: &str) -> bool {
        self.keys.read().unwrap().contains_key(&hash(k))
    }
    /// Never blocks a request: if the queue is full the event is dropped.
    pub fn send(&self, e: Event) {
        let _ = self.tx.try_send(e);
    }
}
fn run(mut c: Connection, rx: Receiver<Event>) {
    let mut pruned: Option<Instant> = None;
    let mut open = true;
    while open {
        let (mut counts, mut hard, mut fb) = (HashMap::<(&str, &str), u64>::new(), HashMap::<String, (&str, String, u64)>::new(), vec![]);
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Count { endpoint, outcome }) => *counts.entry((endpoint, outcome)).or_default() += 1,
                Ok(Event::Hard { query, reason, answer }) => hard.entry(query).or_insert((reason, answer, 0)).2 += 1,
                Ok(Event::Feedback { query, expected, comment }) => fb.push((query, expected, comment)),
                Err(RecvTimeoutError::Timeout) => break,
                Err(_) => {
                    open = false;
                    break;
                }
            }
        }
        let mut save = || -> Result<()> {
            if pruned.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                let d = format!("-{KEEP_DAYS} days");
                c.execute("DELETE FROM hard WHERE last < date('now',?)", [&d])?;
                // One bad import can add hundreds of thousands of rows; the least common are of least use.
                c.execute("DELETE FROM hard WHERE rowid IN (SELECT rowid FROM hard ORDER BY n DESC,last DESC LIMIT -1 OFFSET 200000)", [])?;
                c.execute("DELETE FROM feedback WHERE day < date('now',?)", [&d])?;
                pruned = Some(Instant::now());
            }
            if counts.is_empty() && hard.is_empty() && fb.is_empty() {
                return Ok(());
            }
            let t = c.transaction()?;
            for ((e, o), n) in &counts {
                t.execute(
                    "INSERT INTO count VALUES(date('now'),?,?,?) ON CONFLICT DO UPDATE SET n=n+excluded.n",
                    params![e, o, *n as i64],
                )?;
            }
            for (q, (r, a, n)) in &hard {
                t.execute("INSERT INTO hard VALUES(?,?,?,?,date('now'),date('now')) ON CONFLICT DO UPDATE SET n=n+excluded.n,reason=excluded.reason,answer=excluded.answer,last=excluded.last", params![q, r, a, *n as i64])?;
            }
            for (q, e, m) in &fb {
                t.execute("INSERT INTO feedback(query,expected,comment) VALUES(?,?,?)", params![q, e, m])?;
            }
            t.commit()?;
            Ok(())
        };
        if let Err(e) = save() {
            tracing::warn!("saving usage: {e}");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_and_revokes() {
        let p = std::env::temp_dir().join(format!("geoau-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let k = add_key(&open(&p).unwrap(), "a").unwrap();
        let s = Store::start(&p).unwrap();
        assert!(s.key(&k));
        assert!(!s.key("nope"));
        for _ in 0..3 {
            s.send(Event::Hard { query: "x".into(), reason: "not_found", answer: String::new() });
        }
        std::thread::sleep(Duration::from_millis(2600));
        let c = open(&p).unwrap();
        assert_eq!(c.query_row("SELECT n FROM hard WHERE query='x'", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
        c.execute("UPDATE key SET revoked=date('now')", []).unwrap();
        s.reload().unwrap();
        assert!(!s.key(&k));
        for x in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{x}", p.display()));
        }
    }
}
