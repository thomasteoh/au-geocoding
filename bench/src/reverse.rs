//! Nearest address to a point. Longitude is scaled by cos(lat) of the query.
use crate::{data::Data, util::*};
use static_aabb2d_index::StaticAABB2DIndexBuilder;
struct Q {
    y: i32,
    x: i32,
    best: f64,
}
#[inline]
fn d2(q: (i32, i32), c: f64, y: i32, x: i32) -> f64 {
    let a = (q.0 as f64) - y as f64;
    let b = ((q.1 as f64) - x as f64) * c;
    a * a + b * b
}
fn build(p: &mut [(i32, i32)], ax: bool) {
    // implicit kd-tree: the median of each range is its node
    if p.len() <= 16 {
        return;
    }
    let m = p.len() / 2;
    if ax {
        p.select_nth_unstable_by_key(m, |v| v.1);
    } else {
        p.select_nth_unstable_by_key(m, |v| v.0);
    }
    let (a, b) = p.split_at_mut(m);
    build(a, !ax);
    build(&mut b[1..], !ax);
}
fn kd(p: &[(i32, i32)], ax: bool, q: (i32, i32), c: f64, best: &mut f64) {
    if p.len() <= 16 {
        for v in p {
            *best = best.min(d2(q, c, v.0, v.1));
        }
        return;
    }
    let m = p.len() / 2;
    let v = p[m];
    *best = best.min(d2(q, c, v.0, v.1));
    let s = if ax { (q.1 as f64 - v.1 as f64) * c } else { q.0 as f64 - v.0 as f64 };
    let (n, f) = if s < 0.0 { (&p[..m], &p[m + 1..]) } else { (&p[m + 1..], &p[..m]) };
    kd(n, !ax, q, c, best);
    if s * s < *best {
        kd(f, !ax, q, c, best);
    }
}
pub fn run(d: &Data) -> anyhow::Result<()> {
    let mut p: Vec<(i32, i32)> = d.lat.iter().zip(&d.lon).map(|(&a, &b)| (a, b)).collect();
    p.sort_unstable();
    p.dedup();
    println!("distinct points {}", p.len());
    let mut r = Rng(3);
    let mut t = p.clone();
    build(&mut t, false);
    let mut mk = |spread: usize, n: usize| -> Vec<Q> {
        (0..n)
            .map(|_| {
                let v = p[r.below(p.len())];
                let (y, x) = (v.0 + r.below(spread) as i32 - spread as i32 / 2, v.1 + r.below(spread) as i32 - spread as i32 / 2);
                let mut b = f64::MAX;
                kd(&t, false, (y, x), (y as f64 / 1e7).to_radians().cos(), &mut b);
                Q { y, x, best: b }
            })
            .collect()
    };
    for (label, qs) in [("near an address (~50 m)", mk(10_000, 50_000)), ("remote (~50 km)", mk(10_000_000, 5_000))] {
        println!("-- {label}");
        bench("k-d tree, no pointers", (p.len() * 8) as f64 / 1e6, &qs, |q| {
            let mut b = f64::MAX;
            kd(&t, false, (q.y, q.x), (q.y as f64 / 1e7).to_radians().cos(), &mut b);
            b == q.best
        });
        // Grid: points sorted by cell key, sparse cell directory, growing rings.
        const G: i32 = 20_000; // 0.002 deg
        let key = |y: i32, x: i32| ((y.div_euclid(G) + 40_000) as u64) << 32 | (x.div_euclid(G)) as u32 as u64;
        let mut g = p.clone();
        g.sort_unstable_by_key(|v| key(v.0, v.1));
        let mut dir: rustc_hash::FxHashMap<u64, (u32, u32)> = Default::default();
        for (i, v) in g.iter().enumerate() {
            dir.entry(key(v.0, v.1)).or_insert((i as u32, 0)).1 = i as u32 + 1;
        }
        let mb = (g.len() * 8 + dir.capacity() * 17) as f64 / 1e6;
        let n = if label.starts_with("remote") { 200 } else { qs.len() };
        bench("fixed grid, growing rings", mb, &qs[..n], |q| {
            let c = (q.y as f64 / 1e7).to_radians().cos();
            let (cy, cx) = (q.y.div_euclid(G), q.x.div_euclid(G));
            let mut b = f64::MAX;
            for ring in 0..3000i32 {
                if ring > 0 {
                    let m = (ring - 1) as f64 * G as f64 * c;
                    if m * m > b {
                        break;
                    }
                }
                let mut cell = |y: i32, x: i32| {
                    if let Some(&(s, e)) = dir.get(&(((y + 40_000) as u64) << 32 | x as u32 as u64)) {
                        for v in &g[s as usize..e as usize] {
                            b = b.min(d2((q.y, q.x), c, v.0, v.1));
                        }
                    }
                };
                if ring == 0 {
                    cell(cy, cx);
                    continue;
                }
                for k in -ring..=ring {
                    cell(cy - ring, cx + k);
                    cell(cy + ring, cx + k);
                    if k.abs() != ring {
                        cell(cy + k, cx - ring);
                        cell(cy + k, cx + ring);
                    }
                }
            }
            b == q.best
        });
    }
    let qs = mk(10_000, 50_000);
    let mut b = StaticAABB2DIndexBuilder::<i32>::new(p.len());
    for v in &p {
        b.add(v.0, v.1, v.0, v.1);
    }
    let ix = b.build()?;
    println!("-- near an address (~50 m), box search then nearest");
    bench("packed Hilbert R-tree", (p.len() * 20) as f64 / 1e6 * 1.07, &qs, |q| {
        let c = (q.y as f64 / 1e7).to_radians().cos();
        let mut w = 5_000i32;
        loop {
            let mut m = f64::MAX;
            ix.visit_query(q.y - w, q.x - w, q.y + w, q.x + w, &mut |i: usize| {
                m = m.min(d2((q.y, q.x), c, p[i].0, p[i].1));
            });
            if m <= (w as f64 * c).powi(2) {
                return m == q.best;
            }
            w *= 2;
            if w > 1 << 28 {
                return false;
            }
        }
    });
    Ok(())
}
