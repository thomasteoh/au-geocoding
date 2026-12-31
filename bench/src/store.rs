//! Record storage: rows vs columns, memory vs mapped file, and cold reads.
use crate::{data::Data, exact::queries, util::*};
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::AsRawFd,
    time::Instant,
};
fn evict(f: &File) {
    f.sync_all().ok();
    unsafe {
        libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
    }
}
pub fn run(d: &Data) -> anyhow::Result<()> {
    let n = d.num.len();
    // 24-byte rows: num, flat, lat, lon, and an 8-byte id stand-in
    let p = "data/bench/rows.bin";
    {
        let mut w = std::io::BufWriter::new(File::create(p)?);
        for i in 0..n {
            for v in [d.num[i], d.flat[i], d.lat[i] as u32, d.lon[i] as u32, i as u32, 0] {
                w.write_all(&v.to_le_bytes())?;
            }
        }
        w.flush()?;
    }
    let f = File::open(p)?;
    let t = Instant::now();
    evict(&f);
    let mut heap = Vec::new();
    File::open(p)?.read_to_end(&mut heap)?;
    println!("read whole file to memory, cold: {:.2}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let m = unsafe { memmap2::Mmap::map(&f)? };
    println!("map file: {:.6}s", t.elapsed().as_secs_f64());
    let qs = queries(d, 200_000);
    let g = |b: &[u8], i: usize, k: usize| {
        let o = i * 24 + k * 4;
        u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
    };
    let find = |b: &[u8], q: &crate::exact::Q| {
        let (mut lo, hi0) = (d.st_off[q.st as usize] as usize, d.st_off[q.st as usize + 1] as usize);
        let mut hi = hi0;
        while lo < hi {
            let x = (lo + hi) / 2;
            if g(b, x, 0) < q.num { lo = x + 1 } else { hi = x }
        }
        let mut s = 0u32;
        let mut i = lo;
        while i < hi0 && g(b, i, 0) == q.num && i < lo + 5 {
            s = s.wrapping_add(g(b, i, 2) ^ g(b, i, 3));
            i += 1;
        }
        std::hint::black_box(s);
        i > lo
    };
    evict(&f);
    {
        let mut c: Vec<u64> = qs[..2000]
            .iter()
            .map(|q| {
                let t = Instant::now();
                find(&m, q);
                t.elapsed().as_nanos() as u64
            })
            .collect();
        c.sort_unstable();
        println!("mapped rows, first touch (cold, 2000 lookups): p50 {:.0}us p99 {:.0}us", c[1000] as f64 / 1e3, c[1980] as f64 / 1e3);
    }
    for b in m.chunks(4096) {
        std::hint::black_box(b[0]);
    }
    let mb = heap.len() as f64 / 1e6;
    bench("rows in memory", mb, &qs, |q| find(&heap, q));
    bench("rows in a mapped file", mb, &qs, |q| find(&m, q));
    bench("columns in memory", mb, &qs, |q| {
        let (a, e) = (d.st_off[q.st as usize] as usize, d.st_off[q.st as usize + 1] as usize);
        let lo = a + d.num[a..e].partition_point(|&x| x < q.num);
        let mut i = lo;
        let mut s = 0u32;
        while i < e && d.num[i] == q.num && i < lo + 5 {
            s = s.wrapping_add((d.lat[i] ^ d.lon[i]) as u32);
            i += 1;
        }
        std::hint::black_box(s);
        i > lo
    });
    Ok(())
}
