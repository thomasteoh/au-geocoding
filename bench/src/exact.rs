//! Exact lookup: name + locality + number -> address row.
use crate::{data::Data, util::*};
use fst::MapBuilder;
use rusqlite::Connection;
use rustc_hash::FxHashMap;
pub struct Q {
    pub name: String,
    pub loc: String,
    pub num: u32,
    pub st: u32,
}
pub fn queries(d: &Data, n: usize) -> Vec<Q> {
    let mut r = Rng(0x9E3779B97F4A7C15);
    let mut v = Vec::new();
    while v.len() < n {
        let a = r.below(d.num.len());
        if d.num[a] == 0 {
            continue;
        }
        let s = d.st_off.partition_point(|&o| o as usize <= a) - 1;
        v.push(Q { name: d.names[d.st_name[s] as usize].clone(), loc: d.locs[d.st_loc[s] as usize].clone(), num: d.num[a], st: s as u32 });
    }
    v
}
fn house(d: &Data, s: usize, num: u32) -> bool {
    let (a, b) = (d.st_off[s] as usize, d.st_off[s + 1] as usize);
    d.num[a..b].binary_search(&num).is_ok()
}
pub fn run(d: &Data) -> anyhow::Result<()> {
    let qs = queries(d, 200_000);
    let ns = d.st_name.len();
    // streets are sorted by (loc, name, type, pc)
    let same = |s: usize, l: u32, n: u32| s < ns && d.st_loc[s] == l && d.st_name[s] == n;
    let scan = |mut s: usize, l: u32, n: u32, num: u32| {
        while same(s, l, n) {
            if house(d, s, num) {
                return true;
            }
            s += 1;
        }
        false
    };

    bench("sorted arrays, binary search", (ns * 20) as f64 / 1e6, &qs, |q| {
        let (Ok(l), Ok(n)) = (d.locs.binary_search(&q.loc), d.names.binary_search(&q.name)) else { return false };
        let (l, n) = (l as u32, n as u32);
        let mut lo = 0;
        let mut hi = ns;
        while lo < hi {
            let m = (lo + hi) / 2;
            if (d.st_loc[m], d.st_name[m]) < (l, n) { lo = m + 1 } else { hi = m }
        }
        scan(lo, l, n, q.num)
    });

    let hn: FxHashMap<&str, u32> = d.names.iter().enumerate().map(|(i, s)| (s.as_str(), i as u32)).collect();
    let hl: FxHashMap<&str, u32> = d.locs.iter().enumerate().map(|(i, s)| (s.as_str(), i as u32)).collect();
    let mut hs: FxHashMap<u64, u32> = FxHashMap::default();
    for s in (0..ns).rev() {
        hs.insert((d.st_loc[s] as u64) << 32 | d.st_name[s] as u64, s as u32);
    }
    let hmb = (hs.capacity() * 17 + hn.capacity() * 25 + hl.capacity() * 25) as f64 / 1e6;
    bench("hash maps", hmb, &qs, |q| {
        let (Some(&l), Some(&n)) = (hl.get(q.loc.as_str()), hn.get(q.name.as_str())) else { return false };
        hs.get(&((l as u64) << 32 | n as u64)).is_some_and(|&s| scan(s as usize, l, n, q.num))
    });

    let mut keys: Vec<(String, u32)> =
        hs.iter().map(|(k, &s)| (format!("{}|{}", d.locs[(k >> 32) as usize], d.names[*k as u32 as usize]), s)).collect();
    keys.sort();
    let mut b = MapBuilder::memory();
    for (k, s) in &keys {
        b.insert(k, *s as u64)?;
    }
    let m = b.into_map();
    bench("one FST: locality|street", m.as_fst().as_bytes().len() as f64 / 1e6, &qs, |q| {
        m.get(format!("{}|{}", q.loc, q.name)).is_some_and(|s| scan(s as usize, d.st_loc[s as usize], d.st_name[s as usize], q.num))
    });

    // Locality slice then a scan of its (few) streets by name id.
    let mut lo = vec![0u32; d.locs.len() + 1];
    for &l in &d.st_loc {
        lo[l as usize + 1] += 1;
    }
    for i in 1..lo.len() {
        lo[i] += lo[i - 1];
    }
    bench("locality hash, street slice", (ns * 20 + lo.len() * 4) as f64 / 1e6, &qs, |q| {
        let (Some(&l), Some(&n)) = (hl.get(q.loc.as_str()), hn.get(q.name.as_str())) else { return false };
        let (a, b) = (lo[l as usize] as usize, lo[l as usize + 1] as usize);
        scan(a + d.st_name[a..b].partition_point(|&x| x < n), l, n, q.num)
    });

    let p = "data/bench/compact.db";
    if !std::path::Path::new(p).exists() {
        let mut c = Connection::open(p)?;
        c.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; CREATE TABLE street(id INTEGER PRIMARY KEY,name TEXT,loc TEXT,type TEXT,pc INT); CREATE TABLE addr(st INT,num INT,flat INT,k INT,lat INT,lon INT,PRIMARY KEY(st,num,flat,k)) WITHOUT ROWID; CREATE VIRTUAL TABLE rt USING rtree_i32(id,x0,x1,y0,y1);")?;
        let t = c.transaction()?;
        {
            let mut i = t.prepare("INSERT INTO street VALUES(?,?,?,?,?)")?;
            let mut a = t.prepare("INSERT INTO addr VALUES(?,?,?,?,?,?)")?;
            for s in 0..ns {
                i.execute((
                    s as i64,
                    &d.names[d.st_name[s] as usize],
                    &d.locs[d.st_loc[s] as usize],
                    &d.types[d.st_type[s] as usize],
                    d.st_pc[s],
                ))?;
                for k in d.st_off[s] as usize..d.st_off[s + 1] as usize {
                    a.execute((s as i64, d.num[k], d.flat[k], k as i64, d.lat[k], d.lon[k]))?;
                }
            }
            t.execute_batch("CREATE INDEX st_i ON street(name,loc)")?;
        }
        t.commit()?;
    }
    thread_local!(static C: Connection = { let c = Connection::open("data/bench/compact.db").unwrap(); c.execute_batch("PRAGMA mmap_size=4000000000; PRAGMA cache_size=-20000").unwrap(); c });
    bench("SQLite, street-first layout", std::fs::metadata(p)?.len() as f64 / 1e6, &qs[..50_000], |q| {
        C.with(|c| {
            c.prepare_cached("SELECT a.lat FROM street s JOIN addr a ON a.st=s.id AND a.num=?3 WHERE s.name=?1 AND s.loc=?2 LIMIT 1")
                .unwrap()
                .query_row((&q.name, &q.loc, q.num), |r| r.get::<_, i64>(0))
                .is_ok()
        })
    });
    Ok(())
}
