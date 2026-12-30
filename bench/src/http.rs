//! Load test over keep-alive connections: bench http HOST:PORT QUERIES KEY CONNECTIONS [runs 10 s]
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn run(host: &str, file: &str, key: &str, conns: usize) -> anyhow::Result<()> {
    let qs: Vec<String> = std::fs::read_to_string(file)?
        .lines()
        .map(|l| format!("GET /v1/search?q={} HTTP/1.1\r\nHost: x\r\nX-API-Key: {key}\r\n\r\n", enc(l.split('\t').next().unwrap())))
        .collect();
    let start = Instant::now();
    let mut all: Vec<(u32, bool)> = std::thread::scope(|s| {
        let h: Vec<_> = (0..conns)
            .map(|k| {
                let qs = &qs;
                s.spawn(move || {
                    let c = TcpStream::connect(host).unwrap();
                    c.set_nodelay(true).unwrap();
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut w = c;
                    let mut out = vec![];
                    let mut i = k * 7919;
                    let mut body = vec![];
                    while start.elapsed() < Duration::from_secs(10) {
                        let t = Instant::now();
                        w.write_all(qs[i % qs.len()].as_bytes()).unwrap();
                        i += 1;
                        let (mut n, mut ok) = (0usize, false);
                        let mut l = String::new();
                        loop {
                            l.clear();
                            r.read_line(&mut l).unwrap();
                            if l.starts_with("HTTP/1.1 200") {
                                ok = true;
                            }
                            if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                                n = v.trim().parse().unwrap();
                            }
                            if l == "\r\n" {
                                break;
                            }
                        }
                        body.resize(n, 0);
                        r.read_exact(&mut body).unwrap();
                        out.push((t.elapsed().as_micros() as u32, ok));
                    }
                    out
                })
            })
            .collect();
        h.into_iter().flat_map(|x| x.join().unwrap()).collect()
    });
    let secs = start.elapsed().as_secs_f64();
    let bad = all.iter().filter(|x| !x.1).count();
    all.sort_unstable();
    let p = |x: f64| all[((all.len() - 1) as f64 * x) as usize].0 as f64 / 1000.0;
    println!(
        "{conns:>4} connections  {:>8.0}/s  p50 {:.2} ms  p99 {:.2} ms  max {:.1} ms  errors {bad}",
        all.len() as f64 / secs,
        p(0.5),
        p(0.99),
        p(1.0)
    );
    Ok(())
}
