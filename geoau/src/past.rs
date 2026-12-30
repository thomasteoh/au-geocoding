//! Loads the changes between past G-NAF releases, as `scripts/past.py` finds them, into a file of their own.
//! That file never changes afterwards, so the daily backups leave it out.
use crate::{file::GEO, history::*, search::*, text::*};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use rustc_hash::FxHashSet;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::Path,
};

/// The fields of one address, in the order the script writes them.
const N: usize = 15;
/// "UNIT 5A" as "Unit 5A": only the kind of unit is a word.
fn kind_number(s: &str, plain: &str) -> String {
    match s.rsplit_once(' ') {
        Some((k, n)) => format!("{} {n}", title(k)),
        None if s.is_empty() => String::new(),
        None if s.bytes().any(|b| b.is_ascii_digit()) || s.len() == 1 => format!("{plain} {s}"),
        None => title(s),
    }
}
/// GDA94 to GDA2020: the seven-parameter transformation published by ICSM (EPSG:8048).
pub fn gda2020(lat: f64, lon: f64) -> LatLon {
    const A: f64 = 6_378_137.0;
    const F: f64 = 1.0 / 298.257222101;
    let e2 = F * (2.0 - F);
    let (p, l) = (lat.to_radians(), lon.to_radians());
    let v = A / (1.0 - e2 * p.sin().powi(2)).sqrt();
    let (x, y, z) = (v * p.cos() * l.cos(), v * p.cos() * l.sin(), v * (1.0 - e2) * p.sin());
    let r = |s: f64| (s / 3600.0).to_radians();
    let (rx, ry, rz, k) = (r(-0.0394924), r(-0.0327221), r(-0.0328979), 1.0 - 0.009994e-6);
    let (x, y, z) = (0.06155 + k * (x + rz * y - ry * z), -0.01087 + k * (-rz * x + y + rx * z), -0.04019 + k * (ry * x - rx * y + z));
    let w = x.hypot(y);
    let mut p = z.atan2(w * (1.0 - e2));
    for _ in 0..5 {
        let v = A / (1.0 - e2 * p.sin().powi(2)).sqrt();
        p = (z + e2 * v * p.sin()).atan2(w);
    }
    let e7 = |d: f64| (d * 1e7).round() / 1e7;
    LatLon { lat: e7(p.to_degrees()), lon: e7(y.atan2(x).to_degrees()) }
}
fn accuracy(s: &str) -> &'static str {
    // The words of G-NAF's code table, by the same groups as GEO.
    let is = |c: &str| GEO.iter().find(|g| g.0 == c).map_or("unknown", |g| g.1);
    match s {
        "PROPERTY CENTROID" => is("PC"),
        "PROPERTY CENTROID MANUAL" => is("PCM"),
        "PROPERTY ACCESS POINT SETBACK" => is("PAPS"),
        "PROPERTY ACCESS POINT" => is("PAP"),
        "FRONTAGE CENTRE SETBACK" => is("FCS"),
        "FRONTAGE CENTRE" => is("FC"),
        "DRIVEWAY FRONTAGE" => is("DF"),
        "LETTERBOX" => is("LB"),
        "CENTRE-LINE DROPPED FRONTAGE" => is("CDF"),
        "GAP GEOCODE" => is("GG"),
        "STREET LOCALITY" => is("STL"),
        "LOCALITY" => is("LOC"),
        x if x.starts_with("BUILDING") || x.starts_with("EMERGENCY") || x.starts_with("UNIT") || x.contains("DOOR") => "building",
        _ => "unknown",
    }
}
fn place(e: &Engine, id: &str, f: &[&str]) -> Result<Place> {
    let [building, lot, flat, level, first, last, street, typ, suffix, suburb, pc, parcel, geo, lat, lon] = f else {
        anyhow::bail!("{} fields", f.len())
    };
    let state = id[2..5].trim_end_matches('_');
    let parts = Parts {
        building: title(building),
        unit: kind_number(flat, "Unit"),
        level: kind_number(level, "Level"),
        lot: lot.to_string(),
        number: if *first == "0" {
            String::new()
        } else if last.is_empty() {
            first.to_string()
        } else {
            format!("{first}-{last}")
        },
        street: [street, typ, suffix].iter().filter(|x| !x.is_empty()).map(|x| title(x)).collect::<Vec<_>>().join(" "),
        suburb: title(suburb),
        state: state.into(),
        postcode: pc.to_string(),
    };
    let mut p = Engine::blank("address", gda2020(lat.parse()?, lon.parse()?), accuracy(geo), parts);
    p.address = e.line(&p.parts);
    p.parcel = Some(parcel.to_string()).filter(|x| !x.is_empty());
    Ok(p)
}

/// `dir` holds one file for each comparison. `skip` is a state and release already recorded from the releases themselves.
pub fn load(e: &Engine, dir: &Path, out: &Path, history: &Path) -> Result<()> {
    let mut files: Vec<_> =
        std::fs::read_dir(dir)?.filter_map(|x| x.ok().map(|x| x.path())).filter(|p| p.to_string_lossy().ends_with(".tsv.gz")).collect();
    files.sort();
    ensure!(!files.is_empty(), "no .tsv.gz files in {}", dir.display());
    let known: FxHashSet<(String, String)> = if history.exists() {
        let c = Connection::open_with_flags(history, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut q = c.prepare("SELECT id,states FROM release")?;
        let r = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        r.into_iter().flat_map(|(r, s)| s.split(' ').map(|s| (r.clone(), s.to_string())).collect::<Vec<_>>()).collect()
    } else {
        Default::default()
    };
    let part = out.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut c = Connection::open(&part)?;
    c.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;")?;
    c.execute_batch(SCHEMA)?;
    // Rows are numbered from here on.
    c.execute("INSERT INTO change(n,release,type,state,id,address) VALUES(?,'','','','','')", [PAST])?;
    let mut gone: FxHashSet<String> = FxHashSet::default();
    for (k, f) in files.iter().enumerate() {
        let t = c.transaction()?;
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut was, mut now) = (String::new(), String::new());
        {
            let mut put = Put::new(&t)?;
            let r = BufReader::with_capacity(1 << 20, flate2::bufread::MultiGzDecoder::new(BufReader::new(std::fs::File::open(f)?)));
            for (i, l) in r.lines().enumerate() {
                let l = l?;
                let x: Vec<&str> = l.split('\t').collect();
                let bad = || format!("{} line {}", f.display(), i + 1);
                ensure!(x.len() == 5 + 2 * N, "{}: {} columns", bad(), x.len());
                let (id, state) = (x[2], x[2][2..5].trim_end_matches('_'));
                if now.is_empty() {
                    (now, was) = (x[0].into(), x[1].into());
                }
                if known.contains(&(now.clone(), state.into())) {
                    continue;
                }
                let old = (x[3] == "1").then(|| place(e, id, &x[5..5 + N])).transpose().with_context(bad)?;
                let new = (x[4] == "1").then(|| place(e, id, &x[5 + N..])).transpose().with_context(bad)?;
                let (left, came) = (new.is_none(), old.is_none());
                for mut c in differ(id.into(), old, new) {
                    let i = e.by_id(id);
                    if left && i.is_some() {
                        c.kind = "retired";
                    } else if came && gone.contains(id) {
                        c.kind = "returned";
                    }
                    if let Some(i) = i.filter(|_| left || came) {
                        let w = e.versions(i);
                        let at = w.iter().position(|l| l.addr == i).unwrap_or(0);
                        let other = if left { w.get(at + 1) } else { at.checked_sub(1).map(|k| &w[k]) };
                        c.other = other.map(|l| Engine::id_text(&e.d.addrs[l.addr as usize]));
                    }
                    *n.entry(c.kind).or_default() += 1;
                    put.add(&now, &c)?;
                }
                if left {
                    gone.insert(id.into());
                }
            }
        }
        // A state with no change was compared all the same.
        let states: Vec<&str> =
            PIDS.iter().map(|p| p[2..].trim_end_matches('_')).filter(|s| !known.contains(&(now.clone(), s.to_string()))).collect();
        if k == 0 {
            for s in &states {
                t.execute("INSERT INTO baseline VALUES(?,?)", params![s, was])?;
            }
        }
        let (y, m) = now.split_at(4);
        const M: [&str; 4] = ["February", "May", "August", "November"];
        let name = format!("G-NAF {} {y}", M[(m[1..].parse::<usize>()? + 1) / 3 - 1]);
        t.execute("INSERT INTO release VALUES(?,?,?,?)", params![now, name, was, states.join(" ")])?;
        for (k, n) in &n {
            t.execute("INSERT INTO tally VALUES(?,?,?)", params![now, k, *n as i64])?;
        }
        t.commit()?;
        println!("{was} to {now}: {n:?}");
    }
    c.execute("DELETE FROM change WHERE n=?", [PAST])?;
    drop(c);
    println!("{} MB", std::fs::metadata(&part)?.len() / 1_000_000);
    Ok(std::fs::rename(part, out)?)
}
/// How often the text and position made here agree with the data file, over rows of the same release: id and fields.
pub fn agree(e: &Engine, rows: &Path) -> Result<()> {
    let (mut n, mut same, mut near, mut acc, mut parcel, mut shown) = (0, 0, 0, 0, 0, [0; 2]);
    for l in BufReader::new(std::fs::File::open(rows)?).lines() {
        let l = l?;
        let x: Vec<&str> = l.split('\t').collect();
        let p = place(e, x[0], &x[1..])?;
        let Some(i) = e.by_id(x[0]) else { continue };
        let q = e.address(i);
        n += 1;
        same += (p.address == q.address && p.parts.building == q.parts.building) as usize;
        near += (metres(&p.location, &q.location) < 0.1) as usize;
        acc += (p.accuracy == q.accuracy) as usize;
        parcel += (p.parcel == q.parcel) as usize;
        let diff = [(&p.address, &q.address), (p.parcel.as_ref().unwrap_or(&p.address), q.parcel.as_ref().unwrap_or(&p.address))];
        for (k, (a, b)) in diff.into_iter().enumerate().filter(|(_, (a, b))| a != b) {
            shown[k] += 1;
            if shown[k] < 16 {
                println!("{} | {a} | {b}", x[0]);
            }
        }
    }
    println!("{n} compared: {same} same text, {near} within 10 cm, {acc} same accuracy, {parcel} same parcel");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shifts_the_datum() {
        // Melbourne moves about 1.8 m to the north-east.
        let p = gda2020(-37.8096570, 145.0010030);
        let m = metres(&p, &LatLon { lat: -37.8096570, lon: 145.0010030 });
        assert!((1.5..1.9).contains(&m), "{m}");
        assert!(p.lat > -37.8096570 && p.lon > 145.0010030);
    }
    #[test]
    fn reads_units() {
        assert_eq!(kind_number("UNIT 5A", "Unit"), "Unit 5A");
        assert_eq!(kind_number("G12", "Unit"), "Unit G12");
        assert_eq!(kind_number("", "Unit"), "");
    }
}
