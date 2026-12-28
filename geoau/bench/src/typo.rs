//! One random edit in the street name. Right = the true name is among the closest names returned.
use crate::{data::Data, util::*};
use fst::{IntoStreamer, Set, Streamer, automaton::Levenshtein};
use rustc_hash::{FxHashMap, FxHasher};
use std::hash::Hasher;
struct Q {
    bad: String,
    name: u32,
    loc: u32,
}
fn h(b: &[u8]) -> u32 {
    let mut x = FxHasher::default();
    x.write(b);
    (x.finish() >> 20) as u32
}
fn dels(s: &[u8]) -> Vec<u32> {
    let mut v = vec![h(s)];
    let mut t = Vec::new();
    for i in 0..s.len() {
        t.clear();
        t.extend_from_slice(&s[..i]);
        t.extend_from_slice(&s[i + 1..]);
        v.push(h(&t));
    }
    v.sort_unstable();
    v.dedup();
    v
}
fn grams(s: &str) -> Vec<u32> {
    let p = format!("  {s} ");
    let b = p.as_bytes();
    let mut v: Vec<u32> = b.windows(3).map(|w| (w[0] as u32) << 16 | (w[1] as u32) << 8 | w[2] as u32).collect();
    v.sort_unstable();
    v.dedup();
    v
}
pub fn run(d: &Data) -> anyhow::Result<()> {
    let mut r = Rng(77);
    let qs: Vec<Q> = crate::exact::queries(d, 20_000)
        .into_iter()
        .map(|q| Q { bad: edit(&q.name, &mut r), name: d.st_name[q.st as usize], loc: d.st_loc[q.st as usize] })
        .collect();
    let nb: Vec<&[u8]> = d.names.iter().map(|s| s.as_bytes()).collect();
    println!("-- suburb unknown: search all {} names", nb.len());
    bench("scan every name", 0.0, &qs[..1000], |q| {
        nb.iter().enumerate().filter(|(_, n)| osa(q.bad.as_bytes(), n, 1) <= 1).any(|(i, _)| i as u32 == q.name)
    });

    let set = Set::from_iter(&d.names)?;
    let fmb = set.as_fst().as_bytes().len() as f64 / 1e6;
    for e in [1u32, 2] {
        bench(&format!("FST + Levenshtein automaton d={e}"), fmb, &qs[..3000], |q| {
            let Ok(a) = Levenshtein::new(&q.bad, e) else { return false };
            let mut s = set.search(a).into_stream();
            let mut ok = false;
            while let Some(k) = s.next() {
                ok |= k == nb[q.name as usize];
            }
            ok
        });
    }
    // Deletion index: every name under each string made by removing one letter.
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for (i, n) in nb.iter().enumerate() {
        for k in dels(n) {
            pairs.push((k, i as u32));
        }
    }
    pairs.sort_unstable();
    let keys: Vec<u32> = pairs.iter().map(|p| p.0).collect();
    let top: Vec<u32> = {
        let mut t = vec![0u32; 65537];
        for k in &keys {
            t[(k >> 16) as usize + 1] += 1;
        }
        for i in 1..t.len() {
            t[i] += t[i - 1];
        }
        t
    };
    bench("deletion index (sorted, mappable)", (pairs.len() * 8 + top.len() * 4) as f64 / 1e6, &qs, |q| {
        let b = q.bad.as_bytes();
        let mut ok = false;
        for k in dels(b) {
            let hi = (k >> 16) as usize;
            let (a, e) = (top[hi] as usize, top[hi + 1] as usize);
            let mut i = a + keys[a..e].partition_point(|&x| x < k);
            while i < e && keys[i] == k {
                let n = pairs[i].1;
                ok |= osa(b, nb[n as usize], 1) <= 1 && n == q.name;
                i += 1;
            }
        }
        ok
    });
    let mut post: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for (i, n) in d.names.iter().enumerate() {
        for g in grams(n) {
            post.entry(g).or_default().push(i as u32);
        }
    }
    let pmb = post.values().map(|v| v.len() * 4 + 32).sum::<usize>() as f64 / 1e6;
    bench("trigram postings", pmb, &qs[..5000], |q| {
        let g = grams(&q.bad);
        let need = g.len().saturating_sub(4).max(1) as u16;
        let mut c: FxHashMap<u32, u16> = FxHashMap::default();
        for x in &g {
            if let Some(p) = post.get(x) {
                for &n in p {
                    *c.entry(n).or_default() += 1;
                }
            }
        }
        c.iter().filter(|(n, k)| **k >= need && osa(q.bad.as_bytes(), nb[**n as usize], 2) <= 2).any(|(n, _)| *n == q.name)
    });

    println!("-- suburb known: only that suburb's streets");
    let mut lo = vec![0u32; d.locs.len() + 1];
    for &l in &d.st_loc {
        lo[l as usize + 1] += 1;
    }
    for i in 1..lo.len() {
        lo[i] += lo[i - 1];
    }
    bench("scan the suburb's streets d<=2", 0.0, &qs, |q| {
        let mut last = u32::MAX;
        let mut ok = false;
        for &n in &d.st_name[lo[q.loc as usize] as usize..lo[q.loc as usize + 1] as usize] {
            if n == last {
                continue;
            }
            last = n;
            ok |= osa(q.bad.as_bytes(), nb[n as usize], 2) <= 2 && n == q.name;
        }
        ok
    });
    tant(d, &qs)
}
fn tant(d: &Data, qs: &[Q]) -> anyhow::Result<()> {
    use tantivy::{collector::TopDocs, query::*, schema::*, *};
    let mut sb = Schema::builder();
    let (n, l, id) = (sb.add_text_field("n", STRING), sb.add_text_field("l", STRING), sb.add_u64_field("id", STORED | FAST));
    let dir = "data/bench/tantivy";
    std::fs::create_dir_all(dir)?;
    let ix = Index::builder().schema(sb.build()).create_in_dir(dir).or_else(|_| Index::open_in_dir(dir))?;
    let rd = ix.reader()?;
    if rd.searcher().num_docs() == 0 {
        let mut w: IndexWriter = ix.writer(200_000_000)?;
        for s in 0..d.st_name.len() {
            w.add_document(doc!(n => d.names[d.st_name[s] as usize].as_str(), l => d.locs[d.st_loc[s] as usize].as_str(), id => s as u64))?;
        }
        w.commit()?;
        w.wait_merging_threads()?;
        rd.reload()?;
    }
    let mb = std::fs::read_dir(dir)?.map(|e| e.unwrap().metadata().unwrap().len()).sum::<u64>() as f64 / 1e6;
    let sr = rd.searcher();
    bench("tantivy fuzzy street + suburb", mb, &qs[..3000], |q| {
        let bq = BooleanQuery::intersection(vec![
            Box::new(FuzzyTermQuery::new(Term::from_field_text(n, &q.bad), 1, true)) as Box<dyn Query>,
            Box::new(TermQuery::new(Term::from_field_text(l, &d.locs[q.loc as usize]), IndexRecordOption::Basic)),
        ]);
        sr.search(&bq, &TopDocs::with_limit(5).order_by_score()).unwrap().iter().any(|(_, a)| {
            let s = sr.segment_reader(a.segment_ord).fast_fields().u64("id").unwrap().first(a.doc_id).unwrap() as usize;
            d.st_name[s] == q.name
        })
    });
    Ok(())
}
