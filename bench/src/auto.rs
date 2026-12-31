//! Autocomplete: first letters of a street -> the 8 busiest "street type, suburb" entries.
use crate::{data::Data, util::*};
use fst::{Automaton, IntoStreamer, MapBuilder, Streamer, automaton::Str};
use rusqlite::Connection;
pub fn run(d: &Data) -> anyhow::Result<()> {
    let ns = d.st_name.len();
    let mut e: Vec<(String, u32)> = (0..ns)
        .map(|s| {
            (
                format!(
                    "{} {} {} {}",
                    d.names[d.st_name[s] as usize],
                    d.types[d.st_type[s] as usize],
                    d.locs[d.st_loc[s] as usize].replace('|', " "),
                    d.st_pc[s]
                ),
                d.st_off[s + 1] - d.st_off[s],
            )
        })
        .collect();
    e.sort();
    e.dedup_by(|a, b| a.0 == b.0);
    let mut r = Rng(5);
    let mut qs = Vec::new();
    while qs.len() < 20_000 {
        let k = &e[r.below(e.len())].0;
        let n = 1 + r.below(14);
        if k.len() > n {
            qs.push(k[..n].to_string());
        }
    }
    let w: Vec<u32> = e.iter().map(|x| x.1).collect();
    let text: usize = e.iter().map(|x| x.0.len() + 4).sum();
    let range = |q: &str| {
        let a = e.partition_point(|x| x.0.as_str() < q);
        (a, a + e[a..].partition_point(|x| x.0.starts_with(q)))
    };
    let truth = |q: &str| {
        let (a, b) = range(q);
        let mut v: Vec<u32> = w[a..b].to_vec();
        v.sort_unstable_by(|x, y| y.cmp(x));
        v.truncate(8);
        v
    };
    let want: std::collections::HashMap<&str, Vec<u32>> = qs.iter().map(|q| (q.as_str(), truth(q))).collect();
    let top = |it: &mut dyn Iterator<Item = u32>| {
        let mut t = Vec::with_capacity(9);
        for x in it {
            if t.len() < 8 || x > t[7] {
                let p = t.partition_point(|&y| y >= x);
                t.insert(p, x);
                t.truncate(8);
            }
        }
        t
    };

    bench("sorted list, scan the range", (text + ns * 4) as f64 / 1e6, &qs, |q| {
        let (a, b) = range(q);
        top(&mut w[a..b].iter().copied()) == want[q.as_str()]
    });

    // Range-maximum tree over weights: pull the best 8 without scanning the range.
    let sz = w.len().next_power_of_two();
    let mut t = vec![0u32; 2 * sz];
    t[sz..sz + w.len()].copy_from_slice(&w);
    for i in (1..sz).rev() {
        t[i] = t[2 * i].max(t[2 * i + 1]);
    }
    bench("sorted list + range-max tree", (text + t.len() * 4) as f64 / 1e6, &qs, |q| {
        let (a, b) = range(q);
        let mut h = std::collections::BinaryHeap::new();
        let (mut l, mut r) = (a + sz, b + sz);
        while l < r {
            if l & 1 == 1 {
                h.push((t[l], l));
                l += 1
            }
            if r & 1 == 1 {
                r -= 1;
                h.push((t[r], r));
            }
            l >>= 1;
            r >>= 1;
        }
        let mut o = Vec::with_capacity(8);
        while let Some((v, i)) = h.pop() {
            if i >= sz {
                o.push(v);
                if o.len() == 8 {
                    break;
                }
            } else {
                h.push((t[2 * i], 2 * i));
                h.push((t[2 * i + 1], 2 * i + 1));
            }
        }
        o == want[q.as_str()]
    });
    let mut b = MapBuilder::memory();
    for (k, v) in &e {
        b.insert(k, *v as u64)?;
    }
    let m = b.into_map();
    bench("FST prefix walk", m.as_fst().as_bytes().len() as f64 / 1e6, &qs[..4000], |q| {
        let mut s = m.search(Str::new(q).starts_with()).into_stream();
        top(&mut std::iter::from_fn(|| s.next().map(|x| x.1 as u32))) == want[q.as_str()]
    });
    let p = "data/bench/auto.db";
    if !std::path::Path::new(p).exists() {
        let mut c = Connection::open(p)?;
        c.execute_batch("PRAGMA journal_mode=OFF; CREATE TABLE s(k TEXT PRIMARY KEY,w INT) WITHOUT ROWID")?;
        let t = c.transaction()?;
        {
            let mut i = t.prepare("INSERT INTO s VALUES(?,?)")?;
            for x in &e {
                i.execute((&x.0, x.1))?;
            }
        }
        t.commit()?;
    }
    thread_local!(static C: Connection = Connection::open("data/bench/auto.db").unwrap());
    bench("SQLite range + sort", std::fs::metadata(p)?.len() as f64 / 1e6, &qs[..4000], |q| {
        C.with(|c| {
            c.prepare_cached("SELECT w FROM s WHERE k>=?1 AND k<?1||char(127) ORDER BY w DESC LIMIT 8")
                .unwrap()
                .query_map([q], |r| r.get::<_, u32>(0))
                .unwrap()
                .map(|x| x.unwrap())
                .collect::<Vec<_>>()
                == want[q.as_str()]
        })
    });
    Ok(())
}
