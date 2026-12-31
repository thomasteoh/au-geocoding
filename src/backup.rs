//! Backups: one tar file holding what can't be made again, with a checksum for each part.
//! The same file moves an installation to another machine.
use crate::hydrate::Files;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const FORMAT: u64 = 1;
const MANIFEST: &str = "manifest.json";

/// A whole copy of a SQLite file, even while the server writes to it.
pub fn snapshot(from: &Path, to: &Path) -> Result<()> {
    let _ = std::fs::remove_file(to);
    let c = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    c.busy_timeout(Duration::from_secs(30))?;
    c.execute("VACUUM INTO ?", [to.to_str().context("the path is not UTF-8")?]).with_context(|| format!("copying {}", from.display()))?;
    Ok(())
}
fn stamp() -> Result<String> {
    Ok(Connection::open_in_memory()?.query_row("SELECT strftime('%Y%m%d-%H%M%S','now')", [], |r| r.get(0))?)
}
/// Passes bytes through and works out their checksum.
struct Sum<T>(T, Sha256);
impl<T: Read> Read for Sum<T> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.0.read(b)?;
        self.1.update(&b[..n]);
        Ok(n)
    }
}
fn hex(s: Sha256) -> String {
    s.finalize().iter().map(|x| format!("{x:02x}")).collect()
}
/// A temporary folder that only this user can read, removed at the end.
struct Work(PathBuf);
impl Work {
    fn new(dir: &Path, name: &str) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let now = SystemTime::now();
        // Left by a run that was killed.
        for x in std::fs::read_dir(dir)?.flatten().filter(|x| x.file_name().to_string_lossy().starts_with(&format!(".{name}-"))) {
            let old = x.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok());
            if old.is_some_and(|t| t > Duration::from_secs(86_400)) {
                let _ = std::fs::remove_dir_all(x.path());
            }
        }
        let p = dir.join(format!(".{name}-{}", now.duration_since(SystemTime::UNIX_EPOCH)?.as_nanos()));
        std::fs::DirBuilder::new().mode(0o700).create(&p).with_context(|| format!("creating {}", p.display()))?;
        Ok(Self(p))
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `full` adds the address and landmark files and the changes before the first release, which can be made again.
fn write(f: &Files, full: bool, out: impl Write) -> Result<()> {
    let w = Work::new(f.private(), "backup")?;
    let mut parts: Vec<(&str, PathBuf)> = vec![];
    for (n, p) in [("geoau.db", &f.db), ("history.db", &f.history)] {
        if p.exists() {
            snapshot(p, &w.0.join(n))?;
            parts.push((n, w.0.join(n)));
        }
    }
    ensure!(!parts.is_empty(), "nothing to back up in {}", f.dir.display());
    parts.push(("enrich.tsv", f.extra()));
    if full {
        parts.extend([("geoau.bin", f.data.clone()), ("places.bin", f.places.clone()), ("past.db", f.past())]);
    }
    let mut t = tar::Builder::new(out);
    let mut list = serde_json::Map::new();
    let head = |size: u64| {
        let mut h = tar::Header::new_gnu();
        h.set_size(size);
        h.set_mode(0o600);
        h
    };
    for (n, p) in parts {
        // Opened first: a file replaced meanwhile is still read whole.
        let Ok(x) = File::open(&p) else { continue };
        let size = x.metadata()?.len();
        let mut x = Sum(x, Sha256::new());
        t.append_data(&mut head(size), n, &mut x)?;
        list.insert(n.into(), json!({ "bytes": size, "sha256": hex(x.1) }));
    }
    let meta = |p: &Path| crate::file::Sections::open(p).and_then(|s| Ok(s.strs("meta")?.get(0).to_string())).ok();
    // Last, so a backup that was cut short has none.
    let m = json!({ "format": FORMAT, "program": env!("CARGO_PKG_VERSION"), "made": stamp()?, "addresses": meta(&f.data), "map": meta(&f.places), "files": list });
    let m = serde_json::to_vec_pretty(&m)?;
    t.append_data(&mut head(m.len() as u64), MANIFEST, m.as_slice())?;
    t.into_inner()?.flush()?;
    Ok(())
}
fn private(p: &Path) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(p)
        .with_context(|| format!("creating {}", p.display()))
}
/// `out` is a file, "-" for standard output, or a folder, where the newest `keep` backups are kept.
pub fn run(f: &Files, out: &str, full: bool, keep: usize) -> Result<()> {
    if out == "-" {
        return write(f, full, std::io::stdout().lock());
    }
    let dir = Path::new(out).is_dir();
    let to = if dir { Path::new(out).join(format!("geoau-{}.tar", stamp()?)) } else { out.into() };
    let part = to.with_extension("part");
    let r = private(&part).and_then(|mut x| {
        write(f, full, &mut x)?;
        Ok(x.sync_all()?)
    });
    if let Err(e) = r {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &to)?;
    eprintln!("Backed up to {} ({} MB)", to.display(), std::fs::metadata(&to)?.len() / 1_000_000);
    if dir {
        let old = made(Path::new(out))?;
        for p in &old[..old.len().saturating_sub(keep.max(1))] {
            std::fs::remove_file(p)?;
        }
    }
    Ok(())
}
/// The backups in a folder, oldest first. Only names this program gives.
fn made(dir: &Path) -> Result<Vec<PathBuf>> {
    let ours = |n: &str| {
        n.strip_prefix("geoau-")
            .and_then(|n| n.strip_suffix(".tar"))
            .is_some_and(|d| d.len() == 15 && d.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() }))
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|x| x.ok().map(|x| x.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(ours))
        .collect();
    v.sort();
    Ok(v)
}
/// How long ago the newest backup in a folder was made.
pub fn age(dir: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(std::fs::metadata(made(dir).ok()?.last()?).ok()?.modified().ok()?).ok()
}

/// Held by a running server, and by a restore. Without it a restore could swap the database under the server.
/// It is beside the database, so servers with their own keys can use one data folder, which they needn't be able to write to.
pub fn lock(f: &Files) -> Result<File> {
    let l = File::create(f.private().join(".db.lock")).with_context(|| format!("{} is not writable", f.private().display()))?;
    if l.try_lock().is_err() {
        bail!("a server is using {}. Stop it first", f.private().display());
    }
    Ok(l)
}
/// `from` is a file, or "-" for standard input.
pub fn restore(f: &Files, from: &str, force: bool) -> Result<()> {
    std::fs::create_dir_all(&f.dir)?;
    std::fs::create_dir_all(f.private())?;
    let _lock = lock(f)?;
    if f.db.exists() && !force {
        let c = Connection::open_with_flags(&f.db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let n: i64 = c.query_row("SELECT count(*) FROM key", [], |r| r.get(0)).unwrap_or(1);
        ensure!(n == 0, "{} already holds API keys. Use --force to replace them; the current files are kept as *.prev.*", f.db.display());
    }
    let to: BTreeMap<&str, PathBuf> = BTreeMap::from([
        ("geoau.db", f.db.clone()),
        ("history.db", f.history.clone()),
        ("enrich.tsv", f.extra()),
        ("geoau.bin", f.data.clone()),
        ("places.bin", f.places.clone()),
        ("past.db", f.past()),
    ]);
    // Each file is unpacked in the folder it goes to, as the two may be on different disks.
    let (shared, own) = (Work::new(&f.dir, "restore")?, Work::new(f.private(), "restore")?);
    let at = |n: &str| if n == "geoau.db" { &own } else { &shared }.0.join(n);
    let input: Box<dyn Read> = if from == "-" {
        Box::new(std::io::stdin().lock())
    } else {
        Box::new(File::open(from).with_context(|| format!("opening {from}"))?)
    };
    let (mut got, mut manifest) = (BTreeMap::new(), None);
    for x in tar::Archive::new(input).entries()? {
        let x = x.context("this is not a geoau backup, or it is cut short")?;
        let n = x.path()?.to_string_lossy().to_string();
        if n == MANIFEST {
            manifest = Some(serde_json::from_reader::<_, Value>(x.take(1 << 20))?);
            continue;
        }
        // Only the names above are ever written.
        ensure!(to.contains_key(n.as_str()) && x.header().entry_type().is_file(), "unexpected file in the backup: {n}");
        let mut x = Sum(x, Sha256::new());
        let mut o = private(&at(&n))?;
        std::io::copy(&mut x, &mut o).with_context(|| format!("unpacking {n}"))?;
        o.sync_all()?;
        got.insert(n, hex(x.1));
    }
    let m = manifest.context("the backup is cut short: it has no manifest")?;
    ensure!(m["format"].as_u64() == Some(FORMAT), "the backup was made by a newer version of geoau");
    let list = m["files"].as_object().context("the manifest lists no files")?;
    ensure!(list.len() == got.len(), "the backup lacks files that its manifest lists");
    for (n, x) in list {
        ensure!(got.get(n).map(String::as_str) == x["sha256"].as_str(), "{n} is damaged");
    }
    for n in got.keys().filter(|n| n.ends_with(".db")) {
        let ok: String = Connection::open(at(n))?.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        ensure!(ok == "ok", "{n} is damaged: {ok}");
    }
    // Everything is whole. Nothing in place has been touched until here.
    for n in got.keys() {
        let cur = &to[n.as_str()];
        if cur.exists() {
            let prev = cur.with_extension(format!("prev.{}", cur.extension().unwrap_or_default().to_string_lossy()));
            if n.ends_with(".db") {
                snapshot(cur, &prev)?;
                // What is left of the old database would be read as part of the new one.
                for e in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{e}", cur.display()));
                }
            } else {
                let _ = std::fs::remove_file(&prev);
                std::fs::hard_link(cur, &prev)?;
            }
        }
        if n != "geoau.db" {
            // As when they were made: the data holds nothing private.
            std::fs::set_permissions(at(n), std::fs::Permissions::from_mode(0o644))?;
        }
        std::fs::rename(at(n), cur)?;
    }
    println!("Restored {} from the backup of {}", got.keys().cloned().collect::<Vec<_>>().join(", "), m["made"].as_str().unwrap_or("?"));
    if !f.data.exists() {
        println!("The addresses were {}. Load them with: geoau hydrate --gnaf <zip>", m["addresses"].as_str().unwrap_or("not loaded"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn files(n: &str) -> Files {
        let dir = std::env::temp_dir().join(format!("geoau-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Files {
            data: dir.join("geoau.bin"),
            places: dir.join("places.bin"),
            db: dir.join("geoau.db"),
            history: dir.join("history.db"),
            dir,
        }
    }
    fn keys(f: &Files) -> Vec<String> {
        let c = Connection::open(&f.db).unwrap();
        let mut q = c.prepare("SELECT name FROM key ORDER BY name").unwrap();
        q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }
    #[test]
    fn there_and_back() {
        let (a, b) = (files("a"), files("b"));
        // The writer stays open, as a server's would, so the key is still in the write-ahead log.
        let c = crate::store::open(&a.db).unwrap();
        crate::store::add_key(&c, "one").unwrap();
        std::fs::write(a.extra(), "s\t1\tx\n").unwrap();
        let tar = a.dir.join("x.tar");
        let t = tar.to_str().unwrap();
        run(&a, t, false, 1).unwrap();
        restore(&b, t, false).unwrap();
        assert_eq!(keys(&b), ["one"]);
        assert_eq!(std::fs::read_to_string(b.extra()).unwrap(), "s\t1\tx\n");
        // Keys are never replaced unasked, and the old ones are kept.
        assert!(restore(&b, t, false).is_err());
        crate::store::add_key(&crate::store::open(&b.db).unwrap(), "two").unwrap();
        restore(&b, t, true).unwrap();
        assert_eq!(keys(&b), ["one"]);
        assert_eq!(keys(&Files { db: b.dir.join("geoau.prev.db"), ..b.clone() }), ["one", "two"]);
        // Not while a server has it.
        let l = lock(&b).unwrap();
        assert!(restore(&b, t, true).is_err());
        drop(l);
        // A damaged or short file changes nothing.
        let whole = std::fs::read(&tar).unwrap();
        let mut bad = whole.clone();
        bad[700] ^= 1;
        for x in [&bad[..], &whole[..whole.len() / 2], &whole[..600], b"nonsense"] {
            std::fs::write(&tar, x).unwrap();
            assert!(restore(&b, t, true).is_err());
            assert_eq!(keys(&b), ["one"]);
        }
        assert!(std::fs::read_dir(&b.dir).unwrap().all(|x| !x.unwrap().file_name().to_string_lossy().starts_with(".restore")));
        for f in [a, b] {
            std::fs::remove_dir_all(f.dir).unwrap();
        }
    }
    #[test]
    fn keys_apart_from_the_data() {
        let (a, b) = (files("apart"), files("apart2"));
        let own = |f: &Files| Files { db: f.dir.join("own/geoau.db"), ..f.clone() };
        let (a2, b2) = (own(&a), own(&b));
        std::fs::create_dir(a2.private()).unwrap();
        crate::store::add_key(&crate::store::open(&a2.db).unwrap(), "one").unwrap();
        std::fs::write(a.extra(), "s\t1\tx\n").unwrap();
        let tar = a2.private().join("x.tar");
        // Nothing is written to the data folder, by a backup or by a server's lock.
        std::fs::set_permissions(&a.dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        run(&a2, tar.to_str().unwrap(), false, 1).unwrap();
        lock(&a2).unwrap();
        std::fs::set_permissions(&a.dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        restore(&b2, tar.to_str().unwrap(), false).unwrap();
        assert_eq!(keys(&b2), ["one"]);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&b2.db), mode(&b.extra())), (0o600, 0o644));
        let mut n: Vec<_> = std::fs::read_dir(&b.dir).unwrap().map(|x| x.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        assert_eq!(n, ["enrich.tsv", "own"]);
        for f in [a, b] {
            std::fs::remove_dir_all(f.dir).unwrap();
        }
    }
    #[test]
    fn keeps_the_newest() {
        let f = files("keep");
        crate::store::open(&f.db).unwrap();
        let d = f.dir.join("b");
        std::fs::create_dir(&d).unwrap();
        for n in ["geoau-20260101-000000.tar", "geoau-20260102-000000.tar", "geoau-mine.tar", "notes.txt"] {
            std::fs::write(d.join(n), "").unwrap();
        }
        run(&f, d.to_str().unwrap(), false, 2).unwrap();
        let mut n: Vec<_> = std::fs::read_dir(&d).unwrap().map(|x| x.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        assert_eq!(n.len(), 4);
        assert!(!n.contains(&"geoau-20260101-000000.tar".to_string()));
        std::fs::remove_dir_all(f.dir).unwrap();
    }
}
