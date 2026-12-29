//! Turns a SQLite copy of G-NAF into the data file.
use crate::{file::*, text::*};
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, Row, types::ValueRef};
use rustc_hash::FxHashMap;
use std::path::Path;

fn s(r: &Row, i: usize) -> String {
    match r.get_ref(i) {
        Ok(ValueRef::Text(t)) => String::from_utf8_lossy(t).trim().to_string(),
        Ok(ValueRef::Integer(n)) => n.to_string(),
        Ok(ValueRef::Real(f)) => (f as i64).to_string(),
        _ => String::new(),
    }
}
fn n(r: &Row, i: usize) -> u32 {
    match r.get_ref(i) {
        Ok(ValueRef::Integer(v)) => v.max(0) as u32,
        Ok(ValueRef::Real(f)) => f.max(0.0) as u32,
        Ok(ValueRef::Text(t)) => std::str::from_utf8(t).ok().and_then(|t| t.trim().parse::<f64>().ok()).unwrap_or(0.0) as u32,
        _ => 0,
    }
}
/// (prefix, digits) of an id like GAVIC411711441, or None if it has another shape.
pub fn pid(p: &str) -> Option<(u8, u32)> {
    if p.len() != 14 || !p.is_ascii() || !p.as_bytes()[5..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some((PIDS.iter().position(|x| *x == &p[..5])? as u8, p[5..].parse().ok()?))
}
#[derive(Default)]
pub struct Pool {
    m: FxHashMap<String, u32>,
    pub v: Vec<String>,
}
impl Pool {
    pub fn with_empty() -> Self {
        let mut p = Self::default();
        p.id("");
        p
    }
    pub fn id(&mut self, s: &str) -> u32 {
        if let Some(i) = self.m.get(s) {
            return *i;
        }
        let i = self.v.len() as u32;
        self.v.push(s.into());
        self.m.insert(s.into(), i);
        i
    }
    /// Sorts the strings and returns old id -> new id.
    fn sort(&mut self) -> Vec<u32> {
        let mut o: Vec<u32> = (0..self.v.len() as u32).collect();
        o.sort_unstable_by(|a, b| self.v[*a as usize].cmp(&self.v[*b as usize]));
        let mut r = vec![0; o.len()];
        for (i, x) in o.iter().enumerate() {
            r[*x as usize] = i as u32;
        }
        self.v = o.iter().map(|i| std::mem::take(&mut self.v[*i as usize])).collect();
        self.m.clear();
        r
    }
}
fn median(v: &mut [i32]) -> i32 {
    let m = v.len() / 2;
    *v.select_nth_unstable(m).1
}

/// Raised whenever the same G-NAF record would be written out differently, so that releases built by
/// different versions are never compared.
const RULES: &str = "2";
/// "G-NAF November 2026" is release 2026-11.
pub fn release_id(name: &str) -> Option<String> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let w: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    w.windows(2).find_map(|w| {
        let m = M.iter().position(|m| w[0].starts_with(m))?;
        (w[1].len() == 4 && w[1].bytes().all(|b| b.is_ascii_digit())).then(|| format!("{}-{:02}", w[1], m + 1))
    })
}
/// Points for streets or suburbs, by id, from every state's file with this ending.
fn points(dir: &Path, end: &str, id: usize) -> Result<FxHashMap<String, (i32, i32)>> {
    let mut o = FxHashMap::default();
    for f in std::fs::read_dir(dir)? {
        let f = f?.path();
        // LOCALITY_POINT is also how STREET_LOCALITY_POINT ends.
        let Some(n) = f.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
        if n.split_once('_').is_none_or(|x| x.1 != end) {
            continue;
        }
        for l in std::fs::read_to_string(&f)?.lines().skip(1) {
            let c: Vec<&str> = l.trim_end().split('|').collect();
            let k = c.len();
            if k > id && c[2].is_empty() {
                let at = |s: &str| s.parse::<f64>().map(|x| (x * 1e7).round() as i32).with_context(|| format!("bad point in {n}: {l}"));
                o.insert(c[id].to_string(), (at(c[k - 1])?, at(c[k - 2])?));
            }
        }
    }
    Ok(o)
}
/// Reads the ADDRESS_FEATURE files, which tie together the ids an address has had.
fn links(dir: &Path, find: &dyn Fn(&str) -> Option<u32>) -> Result<Vec<Link>> {
    let mut o = vec![];
    let mut groups: FxHashMap<String, u32> = FxHashMap::default();
    let (mut files, mut lost) = (0, 0);
    for f in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let f = f?.path();
        if !f.file_name().is_some_and(|n| n.to_string_lossy().ends_with("_ADDRESS_FEATURE_psv.psv")) {
            continue;
        }
        files += 1;
        for l in std::fs::read_to_string(&f)?.lines().skip(1) {
            let c: Vec<&str> = l.trim_end().split('|').collect();
            anyhow::ensure!(c.len() == 6, "unexpected line in {}: {l}", f.display());
            let n = groups.len() as u32;
            let group = *groups.entry(c[1].into()).or_insert(n);
            let Some(addr) = find(c[2]) else {
                lost += 1;
                continue;
            };
            let day = |s: &str| s.replace('-', "").parse().unwrap_or(0);
            let mut what = 0;
            for x in c[5].split('-').filter(|x| !x.is_empty()) {
                what |= 1 << CHANGED.iter().position(|y| y.0 == x).with_context(|| format!("unknown change type {x}"))?;
            }
            o.push(Link { group, from: day(c[3]), to: day(c[4]), addr, what });
        }
    }
    anyhow::ensure!(files > 0, "no ADDRESS_FEATURE files in {}", dir.display());
    // The latest version goes last, even if two start on the same day.
    o.sort_unstable_by_key(|l| (l.group, if l.to == 0 { u32::MAX } else { l.to }, l.from));
    if lost > 0 {
        eprintln!("skipped {lost} earlier versions that are not in the address table");
    }
    Ok(o)
}

pub fn build(db: &str, history: Option<&Path>, out: &Path, release: &str) -> Result<()> {
    anyhow::ensure!(release_id(release).is_some(), "the release needs a month and year, such as \"G-NAF November 2026\"");
    let t0 = std::time::Instant::now();
    let log = |m: String| eprintln!("[{:>5.1}s] {m}", t0.elapsed().as_secs_f32());
    let open = || Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI);
    let c = open().context("opening the G-NAF database")?;

    let (mut types, mut suffixes, mut ftypes, mut ltypes) =
        (Pool::with_empty(), Pool::with_empty(), Pool::with_empty(), Pool::with_empty());
    let mut abbr: Vec<(String, u32)> = vec![];
    let each = |c: &Connection, q: &str, f: &mut dyn FnMut(&Row) -> Result<()>| -> Result<()> {
        let mut p = c.prepare(q)?;
        let mut r = p.query([])?;
        while let Some(x) = r.next()? {
            f(x)?;
        }
        Ok(())
    };
    // A cut-down database may lack the tables of other names.
    let each_if = |t: &str, q: &str, f: &mut dyn FnMut(&Row) -> Result<()>| -> Result<()> {
        if c.query_row("SELECT count(*) FROM sqlite_master WHERE name=?", [t], |r| r.get::<_, i64>(0))? == 0 {
            eprintln!("no {t} table; carrying on without it");
            return Ok(());
        }
        each(&c, q, f)
    };
    each(&c, "SELECT code,name FROM STREET_TYPE_AUT", &mut |r| {
        let full = norm(&s(r, 0));
        let i = types.id(&full);
        abbr.push((full, i));
        abbr.push((norm(&s(r, 1)), i));
        Ok(())
    })?;
    for (a, f) in extra_types() {
        let i = types.id(f);
        if !abbr.iter().any(|x| x.0 == *a) {
            abbr.push((a.to_string(), i));
        }
    }
    // "ST" must mean STREET even though SAINT is also spelt ST; the parser decides by position.
    abbr.sort();
    abbr.dedup_by(|a, b| a.0 == b.0);
    let mut sfx: FxHashMap<String, u8> = FxHashMap::default();
    each(&c, "SELECT code,name FROM STREET_SUFFIX_AUT", &mut |r| {
        let i = suffixes.id(&s(r, 1)) as u8;
        sfx.insert(s(r, 0), i);
        Ok(())
    })?;
    let (mut fm, mut lm): (FxHashMap<String, u8>, FxHashMap<String, u8>) = Default::default();
    each(&c, "SELECT code,name FROM FLAT_TYPE_AUT", &mut |r| {
        let i = ftypes.id(&s(r, 1)) as u8;
        fm.insert(s(r, 0), i);
        Ok(())
    })?;
    each(&c, "SELECT code,name FROM LEVEL_TYPE_AUT", &mut |r| {
        let i = ltypes.id(&s(r, 1)) as u8;
        lm.insert(s(r, 0), i);
        Ok(())
    })?;
    let mut st: FxHashMap<String, u8> = FxHashMap::default();
    each(&c, "SELECT state_pid,state_abbreviation FROM STATE", &mut |r| {
        st.insert(s(r, 0), state(&s(r, 1)).context("unknown state")?);
        Ok(())
    })?;

    // Suburbs and streets, as read.
    struct RawLoc {
        name: String,
        state: u8,
        pc: u16,
        at: Option<(i32, i32)>,
    }
    struct RawSt {
        name: String,
        typ: u16,
        sfx: u8,
        loc: u32,
        at: Option<(i32, i32)>,
    }
    // Streets and suburbs with no addresses still have a place on the map.
    let (spt, lpt) = match history {
        Some(h) => (points(h, "STREET_LOCALITY_POINT_psv.psv", 3)?, points(h, "LOCALITY_POINT_psv.psv", 3)?),
        None => Default::default(),
    };
    let (mut li, mut rl): (FxHashMap<String, u32>, Vec<RawLoc>) = Default::default();
    each(&c, "SELECT locality_pid,locality_name,state_pid,primary_postcode,locality_class_code FROM LOCALITY", &mut |r| {
        li.insert(s(r, 0), rl.len() as u32);
        rl.push(RawLoc {
            name: s(r, 1),
            state: st[&s(r, 2)],
            pc: n(r, 3) as u16,
            at: lpt.get(&s(r, 0)).copied().filter(|_| s(r, 4) == "G"),
        });
        Ok(())
    })?;
    let (mut si, mut rs): (FxHashMap<String, u32>, Vec<RawSt>) = Default::default();
    each(
        &c,
        "SELECT street_locality_pid,street_name,street_type_code,street_suffix_code,locality_pid,street_class_code FROM STREET_LOCALITY",
        &mut |r| {
            let Some(&loc) = li.get(&s(r, 4)) else { return Ok(()) };
            si.insert(s(r, 0), rs.len() as u32);
            rs.push(RawSt {
                name: s(r, 1),
                typ: types.id(&norm(&s(r, 2))) as u16,
                sfx: *sfx.get(&s(r, 3)).unwrap_or(&0),
                loc,
                at: spt.get(&s(r, 0)).copied().filter(|_| s(r, 5) == "C"),
            });
            Ok(())
        },
    )?;
    log(format!("{} suburbs, {} streets read", rl.len(), rs.len()));

    // Points and details in parallel; both keyed by id.
    let geo: FxHashMap<&str, u8> = GEO.iter().enumerate().map(|(i, g)| (g.0, i as u8)).collect();
    let (pts, rows) = std::thread::scope(|sc| -> Result<_> {
        let pts = sc.spawn(|| -> Result<Vec<(u64, i32, i32, u8)>> {
            let c = open()?;
            let mut v = Vec::with_capacity(16_200_000);
            each(&c, "SELECT address_detail_pid,latitude,longitude,geocode_type_code FROM ADDRESS_DEFAULT_GEOCODE", &mut |r| {
                if let (Some((p, d)), Ok(la), Ok(lo)) = (pid(&s(r, 0)), r.get::<_, f64>(1), r.get::<_, f64>(2)) {
                    v.push((
                        (p as u64) << 32 | d as u64,
                        (la * 1e7).round() as i32,
                        (lo * 1e7).round() as i32,
                        *geo.get(s(r, 3).as_str()).unwrap_or(&0),
                    ));
                }
                Ok(())
            })?;
            v.sort_unstable_by_key(|x| x.0);
            Ok(v)
        });
        let mut ext = Pool::with_empty();
        let mut parcels: Vec<u8> = vec![];
        let mut rows: Vec<(u32, u32, u32, Addr)> = Vec::with_capacity(16_100_000);
        let mut bad = 0u32;
        each(
            &c,
            "SELECT address_detail_pid,street_locality_pid,number_first_prefix,number_first,number_first_suffix,number_last,number_last_suffix,flat_type_code,flat_number_prefix,flat_number,flat_number_suffix,level_type_code,level_number_prefix,level_number,level_number_suffix,lot_number_prefix,lot_number,lot_number_suffix,building_name,postcode,confidence,alias_principal,primary_secondary,legal_parcel_id FROM ADDRESS_DETAIL WHERE coalesce(date_retired,'')=''",
            &mut |r| {
                let (Some((p, d)), Some(&street)) = (pid(&s(r, 0)), si.get(&s(r, 1))) else {
                    bad += 1;
                    return Ok(());
                };
                let num = n(r, 3);
                let lot = format!("{}{}{}", s(r, 15), s(r, 16), s(r, 17));
                let e = [s(r, 2), s(r, 4), s(r, 6), s(r, 8), s(r, 10), s(r, 12), s(r, 14), lot, s(r, 18)];
                let ext = if e.iter().all(String::is_empty) { 0 } else { ext.id(&e.join("\t")) };
                let conf = match r.get_ref(20) {
                    Ok(ValueRef::Real(f)) => f as i32,
                    Ok(ValueRef::Integer(i)) => i as i32,
                    x => anyhow::bail!("address {} has the confidence {x:?}, which is not a number", s(r, 0)),
                }
                .clamp(-1, 2)
                    + 1;
                let at = parcels.len() as u32;
                let pl = s(r, 23);
                parcels.push(pl.len().min(255) as u8);
                parcels.extend(pl.bytes().take(255));
                rows.push((
                    street,
                    at,
                    0,
                    Addr {
                        num,
                        last: n(r, 5),
                        flat: n(r, 9),
                        lat: 0,
                        lon: 0,
                        pid: d,
                        ext,
                        level: n(r, 13).min(65535) as u16,
                        pc: n(r, 19) as u16,
                        ftype: *fm.get(&s(r, 7)).unwrap_or(&0),
                        ltype: *lm.get(&s(r, 11)).unwrap_or(&0),
                        geo: 0,
                        flags: p | if s(r, 21) == "A" { ALIAS } else { 0 } | if s(r, 22) == "S" { UNIT } else { 0 } | (conf as u8) << 6,
                    },
                ));
                Ok(())
            },
        )?;
        anyhow::ensure!(bad as usize <= rows.len() / 1000, "{bad} addresses have no street or an unusual id: is STREET_LOCALITY complete?");
        eprintln!("skipped {bad} addresses with no street or an unusual id");
        Ok((pts.join().unwrap()?, (rows, ext, parcels)))
    })?;
    let (mut rows, ext, parcels) = rows;
    log(format!("{} addresses, {} points read", rows.len(), pts.len()));
    let before = rows.len();
    rows.retain_mut(|r| {
        let k = ((r.3.flags & 15) as u64) << 32 | r.3.pid as u64;
        match pts.binary_search_by_key(&k, |x| x.0) {
            Ok(i) => {
                (r.3.lat, r.3.lon, r.3.geo) = (pts[i].1, pts[i].2, pts[i].3);
                true
            }
            _ => false,
        }
    });
    drop(pts);
    let lost = before - rows.len();
    anyhow::ensure!(lost <= before / 1000, "{lost} of {before} addresses have no point: is ADDRESS_DEFAULT_GEOCODE complete?");
    if lost > 0 {
        eprintln!("skipped {lost} addresses with no point");
    }

    // Order suburbs by name and state, streets by suburb and name, addresses by street and number.
    let mut names = Pool::default();
    let mut lnames = Pool::default();
    let mut disp = Pool::default();
    let mut ldisp = Pool::default();
    let mut used = vec![false; rs.len()];
    for r in &rows {
        used[r.0 as usize] = true;
    }
    let mut lused = vec![false; rl.len()];
    for (x, u) in rs.iter().zip(&used) {
        lused[x.loc as usize] |= u;
    }
    for (l, x) in lused.iter_mut().zip(&rl) {
        *l |= x.at.is_some();
    }
    for (u, x) in used.iter_mut().zip(&rs) {
        *u |= x.at.is_some() && lused[x.loc as usize];
    }
    let mut lo: Vec<u32> = (0..rl.len() as u32).filter(|i| lused[*i as usize]).collect();
    lo.sort_by(|a, b| {
        let (a, b) = (&rl[*a as usize], &rl[*b as usize]);
        (&a.name, a.state, a.pc).cmp(&(&b.name, b.state, b.pc))
    });
    let mut lnew = vec![u32::MAX; rl.len()];
    for (i, o) in lo.iter().enumerate() {
        lnew[*o as usize] = i as u32;
    }
    let mut so: Vec<u32> = (0..rs.len() as u32).filter(|i| used[*i as usize]).collect();
    so.sort_by(|a, b| {
        let (a, b) = (&rs[*a as usize], &rs[*b as usize]);
        (lnew[a.loc as usize], &a.name, a.typ, a.sfx).cmp(&(lnew[b.loc as usize], &b.name, b.typ, b.sfx))
    });
    let mut snew = vec![u32::MAX; rs.len()];
    for (i, o) in so.iter().enumerate() {
        snew[*o as usize] = i as u32;
    }
    for r in rows.iter_mut() {
        r.0 = snew[r.0 as usize];
    }
    rows.sort_unstable_by_key(|r| (r.0, r.3.num, r.3.last, r.3.flags & (ALIAS | UNIT), r.3.level, r.3.flat, r.3.ext, r.3.pid));
    let mut streets: Vec<Street> = so
        .iter()
        .map(|o| {
            let x = &rs[*o as usize];
            Street {
                loc: lnew[x.loc as usize],
                name: names.id(&norm(&x.name)),
                disp: disp.id(&title(&x.name)),
                typ: x.typ,
                suffix: x.sfx,
                lat: x.at.unwrap_or_default().0,
                lon: x.at.unwrap_or_default().1,
                ..Default::default()
            }
        })
        .collect();
    let mut locs: Vec<Loc> = lo
        .iter()
        .map(|o| {
            let x = &rl[*o as usize];
            let (lat, lon) = x.at.unwrap_or_default();
            Loc {
                name: lnames.id(&norm(&x.name)),
                first: ldisp.id(&title(&x.name)),
                pc: x.pc,
                state: x.state,
                lat,
                lon,
                s: lat,
                n: lat,
                w: lon,
                e: lon,
                ..Default::default()
            }
        })
        .collect();
    let mut at = 0;
    let mut pcm: FxHashMap<(u16, u32), (u32, i64, i64)> = FxHashMap::default();
    let (mut lla, mut llo): (Vec<i32>, Vec<i32>) = Default::default();
    let mut cur = 0u32;
    let close = |l: u32, a: &mut Vec<i32>, o: &mut Vec<i32>, locs: &mut Vec<Loc>| {
        if a.is_empty() {
            return;
        }
        let x = &mut locs[l as usize];
        x.count = a.len() as u32;
        (x.s, x.n) = (*a.iter().min().unwrap(), *a.iter().max().unwrap());
        (x.w, x.e) = (*o.iter().min().unwrap(), *o.iter().max().unwrap());
        x.lat = median(a);
        x.lon = median(o);
        a.clear();
        o.clear();
    };
    for i in 0..streets.len() {
        let a = at;
        while at < rows.len() && rows[at].0 == i as u32 {
            at += 1;
        }
        let l = streets[i].loc;
        if l != cur {
            close(cur, &mut lla, &mut llo, &mut locs);
            cur = l;
        }
        streets[i].first = a as u32;
        if a == at {
            continue;
        }
        let (mut la, mut ln, mut pc) = (vec![], vec![], FxHashMap::<u16, u32>::default());
        for r in &rows[a..at] {
            la.push(r.3.lat);
            ln.push(r.3.lon);
            *pc.entry(r.3.pc).or_default() += 1;
            let e = pcm.entry((r.3.pc, l)).or_default();
            e.0 += 1;
            e.1 += r.3.lat as i64;
            e.2 += r.3.lon as i64;
        }
        lla.extend(&la);
        llo.extend(&ln);
        // A street's point is its middle house, so it is always on the street.
        let mid = {
            let (x, y) = (median(&mut la), median(&mut ln));
            rows[a..at].iter().min_by_key(|r| (r.3.lat as i64 - x as i64).pow(2) + (r.3.lon as i64 - y as i64).pow(2)).unwrap().3
        };
        let x = &mut streets[i];
        x.lat = mid.lat;
        x.lon = mid.lon;
        x.pc = pc.into_iter().max_by_key(|p| (p.1, p.0)).unwrap().0;
    }
    close(cur, &mut lla, &mut llo, &mut locs);
    // A street with no addresses takes the postcode most of its suburb has.
    let mut most: FxHashMap<u32, (u32, u16)> = FxHashMap::default();
    for ((pc, l), v) in &pcm {
        let m = most.entry(*l).or_default();
        *m = (*m).max((v.0, *pc));
    }
    let mut empty = 0;
    for i in 0..streets.len() {
        let end = streets.get(i + 1).map_or(rows.len() as u32, |z| z.first);
        if streets[i].first == end {
            let l = streets[i].loc;
            streets[i].pc = most.get(&l).map_or(locs[l as usize].pc, |m| m.1);
            empty += 1;
        }
    }
    log(format!("sorted: {} streets, {empty} of them with no addresses, and {} suburbs", streets.len(), locs.len()));

    // Names: official first, then aliases.
    let mut keys: Vec<Key> = streets
        .iter()
        .enumerate()
        .map(|(i, x)| Key { loc: x.loc, name: x.name, street: i as u32, typ: x.typ, suffix: x.suffix, alias: 0 })
        .collect();
    each_if(
        "STREET_LOCALITY_ALIAS",
        "SELECT street_locality_pid,street_name,street_type_code,street_suffix_code FROM STREET_LOCALITY_ALIAS",
        &mut |r| {
            if let Some(&x) = si.get(&s(r, 0))
                && snew[x as usize] != u32::MAX
            {
                let i = snew[x as usize];
                let k = Key {
                    loc: streets[i as usize].loc,
                    name: names.id(&norm(&s(r, 1))),
                    street: i,
                    typ: types.id(&norm(&s(r, 2))) as u16,
                    suffix: *sfx.get(&s(r, 3)).unwrap_or(&0),
                    alias: 1,
                };
                let x = &streets[i as usize];
                if (k.name, k.typ, k.suffix) != (x.name, x.typ, x.suffix) {
                    keys.push(k);
                }
            }
            Ok(())
        },
    )?;
    let mut lkeys: Vec<LocKey> = locs.iter().enumerate().map(|(i, l)| LocKey { name: l.name, loc: i as u32, alias: 0 }).collect();
    each_if("LOCALITY_ALIAS", "SELECT locality_pid,name FROM LOCALITY_ALIAS", &mut |r| {
        let nm = s(r, 1);
        let nm = nm.split(" (").next().unwrap();
        if let Some(&x) = li.get(&s(r, 0))
            && lnew[x as usize] != u32::MAX
            && !norm(nm).is_empty()
        {
            let k = LocKey { name: lnames.id(&norm(nm)), loc: lnew[x as usize], alias: 1 };
            if locs[k.loc as usize].name != k.name {
                lkeys.push(k);
            }
        }
        Ok(())
    })?;
    // G-NAF lists many neighbours as other names for a suburb (Richmond for Abbotsford). Where a real
    // suburb has the name in that state, the alias counts for much less.
    let mut at: FxHashMap<(u32, u8), Vec<u32>> = FxHashMap::default();
    for (i, l) in locs.iter().enumerate() {
        at.entry((l.name, l.state)).or_default().push(i as u32);
    }
    lkeys.retain_mut(|k| {
        let l = &locs[k.loc as usize];
        if k.alias == 0 {
            return true;
        }
        let Some(v) = at.get(&(k.name, l.state)) else { return true };
        k.alias = 2;
        v.iter().any(|o| {
            let o = &locs[*o as usize];
            (o.lat - l.lat).abs() < 1_500_000 && (o.lon - l.lon).abs() < 1_500_000
        })
    }); // about 15 km
    let (nr, lr) = (names.sort(), lnames.sort());
    for x in streets.iter_mut() {
        x.name = nr[x.name as usize];
    }
    for x in keys.iter_mut() {
        x.name = nr[x.name as usize];
    }
    for x in locs.iter_mut() {
        x.name = lr[x.name as usize];
    }
    for x in lkeys.iter_mut() {
        x.name = lr[x.name as usize];
    }
    keys.sort_unstable();
    keys.dedup();
    lkeys.sort_unstable();
    lkeys.dedup();
    let index = |n: usize, it: &mut dyn Iterator<Item = u32>| {
        let mut v = vec![0u32; n + 1];
        for x in it {
            v[x as usize + 1] += 1;
        }
        for i in 1..v.len() {
            v[i] += v[i - 1];
        }
        v
    };
    let key_at = index(locs.len(), &mut keys.iter().map(|k| k.loc));
    let name_at = index(names.v.len(), &mut keys.iter().map(|k| k.name));
    let mut by_name: Vec<u32> = (0..keys.len() as u32).collect();
    by_name.sort_unstable_by_key(|i| (keys[*i as usize].name, *i));

    // Autocomplete lines: streets and suburbs, with their busiest-first tree.
    let mut ac: Vec<(String, u32, u32)> = vec![];
    for k in &keys {
        let x = &locs[k.loc as usize];
        let hs = &streets[k.street as usize];
        let cnt = streets.get(k.street as usize + 1).map_or(rows.len() as u32, |z| z.first) - hs.first;
        let mut l = names.v[k.name as usize].clone();
        for p in [
            types.v[k.typ as usize].as_str(),
            suffixes.v[k.suffix as usize].as_str(),
            lnames.v[x.name as usize].as_str(),
            STATES[x.state as usize],
        ] {
            if !p.is_empty() {
                l.push(' ');
                l.push_str(p);
            }
        }
        l.push_str(&format!(" {:04}", hs.pc));
        ac.push((l, k.street, (if k.alias == 1 { cnt / 4 } else { cnt }).max(1)));
    }
    for k in lkeys.iter().filter(|k| k.alias < 2) {
        let x = &locs[k.loc as usize];
        ac.push((
            format!("{} {} {:04}", lnames.v[k.name as usize], STATES[x.state as usize], x.pc),
            k.loc | 1 << 31,
            (if k.alias == 1 { x.count / 4 } else { x.count }).max(1),
        ));
    }
    ac.sort();
    ac.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let sz = ac.len().next_power_of_two();
    let mut mx = vec![0u32; 2 * sz];
    for (i, a) in ac.iter().enumerate() {
        mx[sz + i] = a.2;
    }
    for i in (1..sz).rev() {
        mx[i] = mx[2 * i].max(mx[2 * i + 1]);
    }

    let mut pcs: Vec<PcLoc> = pcm
        .into_iter()
        .filter(|(k, _)| k.0 > 0)
        .map(|((pc, loc), v)| PcLoc { pc, loc, count: v.0, lat: (v.1 / v.0 as i64) as i32, lon: (v.2 / v.0 as i64) as i32, pad: 0 })
        .collect();
    // Postcodes that only hold PO boxes have no addresses; they answer with the suburb they serve.
    for l in include_str!("pobox_postcodes.tsv").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        if let (Some(Ok(pc)), Some(i)) = (
            f.first().map(|x| x.parse::<u16>()),
            locs.iter()
                .position(|x| lnames.v[x.name as usize] == norm(f.get(1).unwrap_or(&"")) && Some(&STATES[x.state as usize]) == f.get(2)),
        ) && !pcs.iter().any(|p| p.pc == pc)
        {
            pcs.push(PcLoc { pc, loc: i as u32, count: 0, lat: locs[i].lat, lon: locs[i].lon, pad: 0 });
        }
    }
    pcs.sort_unstable_by_key(|p| (p.pc, std::cmp::Reverse(p.count), p.loc));

    let mut w = Writer::new(out)?;
    streets.push(Street { first: rows.len() as u32, loc: u32::MAX, ..Default::default() });
    // Reverse lookup: one entry per distinct point, at the main address there, as a balanced tree. Retired addresses are left out.
    let mut pt: Vec<(i32, i32, u8, u32)> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.3.retired() && !matches!(GEO[r.3.geo as usize].1, "street" | "suburb"))
        .map(|(i, r)| (r.3.lat, r.3.lon, r.3.flags & (ALIAS | UNIT) | (r.3.num == 0) as u8, i as u32))
        .collect();
    pt.sort_unstable();
    pt.dedup_by_key(|p| (p.0, p.1));
    let mut points: Vec<Point> = pt.iter().map(|p| Point { lat: p.0, lon: p.1, addr: p.3 }).collect();
    drop(pt);
    crate::reverse::arrange(&mut points, false);
    let k = |i: &u32| {
        let a = &rows[*i as usize].3;
        (a.flags & 15, a.pid)
    };
    let mut by_pid: Vec<u32> = (0..rows.len() as u32).collect();
    by_pid.sort_unstable_by_key(k);
    let find = |p: &str| pid(p).and_then(|x| by_pid.binary_search_by_key(&x, k).ok()).map(|i| by_pid[i]);
    let mut alias_of: Vec<[u32; 2]> = vec![];
    each_if("ADDRESS_ALIAS", "SELECT alias_pid,principal_pid FROM ADDRESS_ALIAS", &mut |r| {
        if let (Some(a), Some(p)) = (find(&s(r, 0)), find(&s(r, 1))) {
            alias_of.push([a, p]);
        }
        Ok(())
    })?;
    alias_of.sort_unstable();
    alias_of.dedup_by_key(|x| x[0]);
    let links = history.map(|h| links(h, &find)).transpose()?.unwrap_or_default();
    let mut link_of: Vec<[u32; 2]> = links.iter().enumerate().map(|(i, l)| [l.addr, i as u32]).collect();
    link_of.sort_unstable();
    log(format!(
        "indexed: {} names, {} suggestions, {} points, {} aliases, {} earlier and later versions",
        names.v.len(),
        ac.len(),
        points.len(),
        alias_of.len(),
        links.len()
    ));

    let mut po = Vec::with_capacity(rows.len() + 1);
    let mut pb: Vec<u8> = Vec::with_capacity(parcels.len());
    for r in &rows {
        po.push(pb.len() as u32);
        let a = r.1 as usize;
        pb.extend_from_slice(&parcels[a + 1..a + 1 + parcels[a] as usize]);
    }
    po.push(pb.len() as u32);
    let addrs: Vec<Addr> = rows.iter().map(|r| r.3).collect();
    let count = addrs.len();
    drop(rows);
    w.put("addrs", &addrs)?;
    w.put("streets", &streets)?;
    w.put("locs", &locs)?;
    w.put("keys", &keys)?;
    w.put("key_at", &key_at)?;
    w.put("by_name", &by_name)?;
    w.put("name_at", &name_at)?;
    w.put("loc_keys", &lkeys)?;
    w.put("pcs", &pcs)?;
    w.put("points", &points)?;
    w.put("by_pid", &by_pid)?;
    w.put("alias_of", &alias_of)?;
    w.put("links", &links)?;
    w.put("link_of", &link_of)?;
    for (n, v) in [
        ("names", &names.v),
        ("loc_names", &lnames.v),
        ("disp", &disp.v),
        ("loc_disp", &ldisp.v),
        ("types", &types.v),
        ("suffixes", &suffixes.v),
        ("ftypes", &ftypes.v),
        ("ltypes", &ltypes.v),
        ("ext", &ext.v),
    ] {
        w.strs(n, v)?;
    }
    w.strs("type_abbr", &abbr.iter().map(|a| format!("{}\t{}", a.0, a.1)).collect::<Vec<_>>())?;
    w.put("parcel.o", &po)?;
    w.put("parcel.t", &pb)?;
    let (a, b) = typo_index(&names.v);
    w.put("nt_top", &a)?;
    w.put("nt_k", &b)?;
    let (a, b) = typo_index(&lnames.v);
    w.put("lt_top", &a)?;
    w.put("lt_k", &b)?;
    w.strs("ac", &ac.iter().map(|a| a.0.clone()).collect::<Vec<_>>())?;
    w.put("ac_ref", &ac.iter().map(|a| a.1).collect::<Vec<_>>())?;
    w.put("ac_max", &mx)?;
    w.strs("meta", &[release.to_string(), count.to_string(), RULES.to_string()])?;
    w.finish()?;
    log(format!("wrote {} ({} MB)", out.display(), std::fs::metadata(out)?.len() / 1_000_000));
    Ok(())
}
