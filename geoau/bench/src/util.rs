use std::time::Instant;
/// xorshift: repeatable queries without a dependency.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }
}
/// Runs f over every query, on 1 and then 6 threads. f returns whether the answer was right.
pub fn bench<Q: Sync>(name: &str, size_mb: f64, qs: &[Q], f: impl Fn(&Q) -> bool + Sync) {
    for q in qs.iter().take(qs.len() / 10) {
        std::hint::black_box(f(q));
    }
    let mut ok = 0usize;
    let mut t: Vec<u64> = qs
        .iter()
        .map(|q| {
            let s = Instant::now();
            ok += f(q) as usize;
            s.elapsed().as_nanos() as u64
        })
        .collect();
    t.sort_unstable();
    let p = |x: f64| t[((t.len() - 1) as f64 * x) as usize] as f64 / 1000.0;
    let s = Instant::now();
    std::thread::scope(|sc| {
        for k in 0..6 {
            let f = &f;
            sc.spawn(move || {
                for q in qs.iter().skip(k).step_by(6) {
                    std::hint::black_box(f(q));
                }
            });
        }
    });
    let qps = qs.len() as f64 / s.elapsed().as_secs_f64();
    println!(
        "{name:<34} {size_mb:>8.1} MB  right {:>6.2}%  p50 {:>9.2}us  p99 {:>9.2}us  6 threads {:>10.0}/s",
        100.0 * ok as f64 / qs.len() as f64,
        p(0.5),
        p(0.99),
        qps
    );
}
/// Applies one random edit (delete, insert, replace or swap) to s.
pub fn edit(s: &str, r: &mut Rng) -> String {
    let mut b: Vec<u8> = s.bytes().collect();
    let c = b'A' + r.below(26) as u8;
    let i = r.below(b.len());
    match r.below(4) {
        0 if b.len() > 1 => {
            b.remove(i);
        }
        1 => b.insert(i, c),
        2 if i + 1 < b.len() => b.swap(i, i + 1),
        _ => b[i] = c,
    }
    String::from_utf8_lossy(&b).into_owned()
}
/// Optimal string alignment distance, giving up above max.
pub fn osa(a: &[u8], b: &[u8], max: usize) -> usize {
    if a.len().abs_diff(b.len()) > max || a.len() > 62 || b.len() > 62 {
        return max + 1;
    }
    let (mut p2, mut p, mut c) = ([0u8; 64], [0u8; 64], [0u8; 64]);
    for j in 0..=b.len() {
        p[j] = j as u8;
    }
    for i in 1..=a.len() {
        c[0] = i as u8;
        let mut m = c[0];
        for j in 1..=b.len() {
            let cost = (a[i - 1] != b[j - 1]) as u8;
            let mut v = (p[j] + 1).min(c[j - 1] + 1).min(p[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(p2[j - 2] + 1);
            }
            c[j] = v;
            m = m.min(v);
        }
        if m as usize > max {
            return max + 1;
        }
        p2 = p;
        p = c;
    }
    p[b.len()] as usize
}
