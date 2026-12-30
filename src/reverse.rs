//! Nearest address: a k-d tree stored as a plain array, where the middle of each range is its node.
use crate::file::Point;
const LEAF: usize = 16;
pub fn arrange(p: &mut [Point], by_lon: bool) {
    if p.len() <= LEAF {
        return;
    }
    let m = p.len() / 2;
    if by_lon {
        p.select_nth_unstable_by_key(m, |v| v.lon);
    } else {
        p.select_nth_unstable_by_key(m, |v| v.lat);
    }
    let (a, b) = p.split_at_mut(m);
    arrange(a, !by_lon);
    arrange(&mut b[1..], !by_lon);
}
pub const M_PER_UNIT: f64 = 0.0111195; // metres in 1e-7 degrees of latitude
pub struct Near {
    q: (f64, f64),
    c: f64,
    n: usize,
    pub best: Vec<(f64, u32)>,
}
impl Near {
    /// The n closest points within max_m metres, nearest first, as (metres, address).
    pub fn search(p: &[Point], lat: f64, lon: f64, n: usize, max_m: f64) -> Vec<(f64, u32)> {
        let mut s = Near { q: (lat * 1e7, lon * 1e7), c: lat.to_radians().cos(), n, best: vec![((max_m / M_PER_UNIT).powi(2), u32::MAX)] };
        s.go(p, false);
        s.best.retain(|b| b.1 != u32::MAX);
        s.best.iter().map(|b| (b.0.sqrt() * M_PER_UNIT, b.1)).collect()
    }
    fn add(&mut self, v: &Point) {
        let a = self.q.0 - v.lat as f64;
        let b = (self.q.1 - v.lon as f64) * self.c;
        let d = a * a + b * b;
        if d < self.worst() {
            let i = self.best.partition_point(|x| x.0 <= d);
            self.best.insert(i, (d, v.addr));
            self.best.truncate(self.n);
        }
    }
    fn worst(&self) -> f64 {
        self.best.last().map_or(f64::MAX, |b| b.0)
    }
    fn go(&mut self, p: &[Point], by_lon: bool) {
        if p.len() <= LEAF {
            for v in p {
                self.add(v);
            }
            return;
        }
        let m = p.len() / 2;
        self.add(&p[m]);
        let s = if by_lon { (self.q.1 - p[m].lon as f64) * self.c } else { self.q.0 - p[m].lat as f64 };
        let (a, b) = if s < 0.0 { (&p[..m], &p[m + 1..]) } else { (&p[m + 1..], &p[..m]) };
        self.go(a, !by_lon);
        if s * s < self.worst() {
            self.go(b, !by_lon);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_a_full_scan() {
        let mut x = 7u64;
        let mut r = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 2_000_000) as i32
        };
        let mut p: Vec<Point> = (0..5000).map(|i| Point { lat: -338_000_000 + r(), lon: 1_510_000_000 + r(), addr: i }).collect();
        let all = p.clone();
        arrange(&mut p, false);
        for _ in 0..200 {
            let (la, lo) = ((-338_000_000 + r()) as f64 / 1e7, (1_510_000_000 + r()) as f64 / 1e7);
            let c = la.to_radians().cos();
            let mut d: Vec<f64> = all
                .iter()
                .map(|v| ((la * 1e7 - v.lat as f64).powi(2) + ((lo * 1e7 - v.lon as f64) * c).powi(2)).sqrt() * M_PER_UNIT)
                .collect();
            d.sort_by(f64::total_cmp);
            let got = Near::search(&p, la, lo, 5, 1e7);
            assert_eq!(got.len(), 5);
            for (g, w) in got.iter().zip(&d) {
                assert!((g.0 - w).abs() < 1e-6);
            }
        }
    }
}
