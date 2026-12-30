//! Accuracy checks. "Sure but wrong" is the number that matters most: a wrong answer marked exact or high.
use crate::{file::*, search::*, text::*};
use anyhow::Result;
use std::{path::Path, time::Instant};

fn sure(p: &Place) -> bool {
    matches!(p.confidence, Some(Confidence::Exact | Confidence::High))
}

pub fn golden(e: &Engine, f: &Path) -> Result<()> {
    let (mut ok, mut n) = (0, 0);
    for l in std::fs::read_to_string(f)?.lines() {
        let Some((q, want)) = l.split_once('\t') else { continue };
        if q.starts_with('#') {
            continue;
        }
        n += 1;
        let a = e.search(q, 5);
        let up = |s: &str| norm(s);
        let w = want.rsplit('@').next().unwrap();
        let boxed = want.contains('@');
        let hit = |p: &Place| -> bool {
            let x = &p.parts;
            let f: Vec<&str> = w.split('|').collect();
            if let Some(s) = w.strip_prefix("locality:") {
                let (a, b) = s.split_once('|').unwrap();
                return p.kind == "suburb" && up(&x.suburb) == up(a) && x.state == b;
            }
            if let Some(s) = w.strip_prefix("postcode:") {
                return x.postcode == s && (boxed || x.street.is_empty());
            }
            if let Some(s) = w.strip_prefix("street:") {
                let (a, b) = s.split_once('|').unwrap();
                return x.number.is_empty() && x.lot.is_empty() && up(&x.street) == up(a) && up(&x.suburb) == up(b);
            }
            if let Some(s) = w.strip_prefix("intersection:") {
                let v: Vec<&str> = s.split('|').collect();
                let mut g: Vec<String> = x.street.split(" & ").map(up).collect();
                g.sort();
                return p.kind == "intersection" && g == [up(v[0]), up(v[1])] && up(&x.suburb) == up(v[2]);
            }
            if f.len() < 4 {
                return false;
            }
            let unit = f.get(4).map(|u| u.trim_start_matches("unit ").to_string());
            (f[0].is_empty()
                || x.number.split('-').next().unwrap().trim_end_matches(char::is_alphabetic) == f[0].trim_end_matches(char::is_alphabetic))
                && up(&x.street) == up(&format!("{} {}", f[1], f[2]))
                && up(&x.suburb) == up(f[3])
                && unit.is_none_or(|u| {
                    if let Some(l) = u.strip_prefix("lot ") {
                        x.lot == l
                    } else if let Some(l) = u.strip_prefix("level ") {
                        x.level.ends_with(l)
                    } else {
                        x.unit.rsplit(' ').next().unwrap() == u
                    }
                })
        };
        let top = a.results.first();
        let good = if w == "(none)" { top.is_none_or(|p| !sure(p)) } else { top.is_some_and(hit) };
        if good {
            ok += 1;
        } else {
            println!(
                "  {q}\n    want {want}\n    got  {}",
                top.map_or("nothing".into(), |p| format!("{} [{:?}] {:?}", p.address, p.confidence.unwrap(), p.notes))
            );
        }
    }
    println!("{ok} of {n} right");
    Ok(())
}

pub struct Rng(pub u64);
impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}
fn typo(s: &str, r: &mut Rng) -> String {
    let mut b: Vec<u8> = s.bytes().collect();
    let i = 1 + r.below(b.len() - 1);
    match r.below(3) {
        0 => {
            b.remove(i);
        }
        1 if i + 1 < b.len() && b[i] != b[i + 1] && b[i] != b' ' && b[i + 1] != b' ' => b.swap(i, i + 1),
        _ => b.insert(i, b'a' + r.below(26) as u8),
    }
    String::from_utf8_lossy(&b).into()
}

pub fn variants(e: &Engine, i: u32, r: &mut Rng) -> Option<Vec<(&'static str, String)>> {
    let d = &e.d;
    let a = &d.addrs[i as usize];
    if a.num == 0 || a.flags & ALIAS > 0 || a.pc == 0 {
        return None;
    }
    let p = e.address(i).parts;
    let s = &d.streets[d.street_of(i) as usize];
    let ty = title(d.types.get(s.typ as u32));
    let name = p.street.strip_suffix(&format!(" {ty}")).unwrap_or(&p.street).to_string();
    if name.len() < 4 || p.suburb.len() < 4 || ty.is_empty() || !name.is_ascii() {
        return None;
    }
    let ab = (0..d.type_abbr.len() as u32)
        .filter_map(|k| d.type_abbr.get(k).split_once('\t'))
        .filter(|x| x.1.parse() == Ok(s.typ))
        .map(|x| x.0)
        .min_by_key(|x| (x.len() < 2, x.len()))
        .unwrap()
        .to_lowercase();
    let u = p.unit.rsplit(' ').next().unwrap_or("");
    let un = if u.is_empty() { p.number.clone() } else { format!("{u}/{}", p.number) };
    let (su, st, pc) = (&p.suburb, &p.state, &p.postcode);
    Some(vec![
        (
            "official form",
            format!("{}{} {}, {su} {st} {pc}", if p.unit.is_empty() { String::new() } else { format!("{}, ", p.unit) }, p.number, p.street),
        ),
        ("lower case, short type", format!("{un} {name} {ab} {su} {st} {pc}").to_lowercase()),
        ("no postcode", format!("{un} {} {su} {st}", p.street)),
        ("no state or postcode", format!("{un} {name} {ab}, {su}")),
        ("no street type", format!("{un} {name}, {su} {st} {pc}")),
        ("no suburb", format!("{un} {} {pc}", p.street)),
        ("typo in street", format!("{un} {} {ty}, {su} {st} {pc}", typo(&name, r))),
        ("typo in suburb", format!("{un} {} {} {st}", p.street, typo(su, r))),
        ("typo in both", format!("{un} {} {ab} {} {st} {pc}", typo(&name, r), typo(su, r))),
        ("wrong postcode", format!("{un} {} {su} {st} {:04}", p.street, a.pc + 1)),
        ("run together, no commas, country", format!("{un} {} {su} {pc} {st} Australia", p.street).to_uppercase()),
        ("number does not exist", format!("98765 {}, {su} {st} {pc}", p.street)),
    ])
}
/// Writes sampled queries to a file, one per line, for load tests.
pub fn dump(e: &Engine, n: usize, f: &Path) -> Result<()> {
    let mut r = Rng(0xfeed_beef_1234_5678);
    let mut o = vec![];
    while o.len() < n {
        let i = r.below(e.d.addrs.len()) as u32;
        if let Some(v) = variants(e, i, &mut r) {
            o.extend(v.into_iter().map(|x| {
                let p = e.address(i);
                format!("{}\t{}\t{}\t{}\t{}", x.1, x.0, p.address, p.location.lat, p.location.lon)
            }));
        }
    }
    Ok(std::fs::write(f, o.join("\n"))?)
}
pub fn sample(e: &Engine, n: usize, show: Option<&str>) -> Result<()> {
    e.d.warm();
    let mut r = Rng(0x1234_5678_9abc_def1);
    let mut sum: Vec<(&str, [u32; 4], Vec<u64>)> = vec![];
    let mut got = 0;
    let mut shown = 0;
    while got < n {
        let i = r.below(e.d.addrs.len()) as u32;
        let Some(v) = variants(e, i, &mut r) else { continue };
        got += 1;
        let t = e.address(i);
        for (k, (name, q)) in v.into_iter().enumerate() {
            if sum.len() <= k {
                sum.push((name, [0; 4], vec![]));
            }
            let s = Instant::now();
            let a = e.search(&q, 5);
            sum[k].2.push(s.elapsed().as_nanos() as u64);
            let near = |p: &Place| ((p.location.lat - t.location.lat).powi(2) + (p.location.lon - t.location.lon).powi(2)).sqrt() < 0.0006;
            let right = |p: &Place| {
                if name == "number does not exist" {
                    p.kind == "street" && p.parts.street == t.parts.street && p.parts.suburb == t.parts.suburb && !sure(p)
                } else {
                    p.parts.street == t.parts.street && p.parts.suburb == t.parts.suburb && p.parts.number == t.parts.number
                        || p.kind == "address" && near(p)
                }
            };
            let top = a.results.first();
            let ok = top.is_some_and(right);
            let bad = !ok && top.is_some_and(sure);
            sum[k].1[0] += 1;
            sum[k].1[1] += ok as u32;
            sum[k].1[2] += a.results.iter().any(right) as u32;
            sum[k].1[3] += bad as u32;
            if !ok && show.is_some_and(|s| s == "all" || s == name || s == "sure" && bad) && shown < 40 {
                shown += 1;
                println!(
                    "{q}\n    want {}\n    got  {}",
                    t.address,
                    top.map_or("nothing".into(), |p| format!("{} [{:?}] {:?}", p.address, p.confidence.unwrap(), p.notes))
                );
            }
        }
    }
    let mut all: Vec<u64> = vec![];
    let mut tot = [0u32; 4];
    println!("{:<34}{:>8}{:>9}{:>17}{:>11}{:>11}", "query style", "first", "in top 5", "sure but wrong", "p50", "p99");
    let pc = |v: &mut Vec<u64>, x: f64| {
        v.sort_unstable();
        v[((v.len() - 1) as f64 * x) as usize] as f64 / 1000.0
    };
    for (name, c, mut t) in sum {
        println!(
            "{name:<34}{:>7.2}%{:>8.2}%{:>16.3}%{:>9.0}us{:>9.0}us",
            100.0 * c[1] as f64 / c[0] as f64,
            100.0 * c[2] as f64 / c[0] as f64,
            100.0 * c[3] as f64 / c[0] as f64,
            pc(&mut t, 0.5),
            pc(&mut t, 0.99)
        );
        for i in 0..4 {
            tot[i] += c[i];
        }
        all.extend(t);
    }
    println!(
        "{:<34}{:>7.2}%{:>8.2}%{:>16.3}%{:>9.0}us{:>9.0}us",
        format!("all {} searches", tot[0]),
        100.0 * tot[1] as f64 / tot[0] as f64,
        100.0 * tot[2] as f64 / tot[0] as f64,
        100.0 * tot[3] as f64 / tot[0] as f64,
        pc(&mut all, 0.5),
        pc(&mut all, 0.99)
    );
    Ok(())
}

/// Rules that must hold for any address, whatever the scoring does: a difference between the text and the answer
/// shows in the notes and lowers the confidence, and spelling that carries no meaning changes nothing.
pub fn contract(e: &Engine, n: usize) -> Result<()> {
    e.d.warm();
    let d = &e.d;
    let mut r = Rng(0x0dd_ba11_5eed_1234);
    let mut sum: Vec<(&str, u32, Vec<String>)> = vec![];
    let mut got = 0;
    while got < n {
        let i = r.below(d.addrs.len()) as u32;
        let a = &d.addrs[i as usize];
        let s = &d.streets[d.street_of(i) as usize];
        let p = e.address(i).parts;
        if a.num == 0
            || a.flags & ALIAS > 0
            || a.pc == 0
            || a.retired()
            || s.typ == 0
            || s.suffix > 0
            || p.number.starts_with(|c: char| c.is_alphabetic())
        {
            continue;
        }
        got += 1;
        let street = d.houses(d.street_of(i));
        let (st, tail) = (&p.street, format!("{} {} {}", p.suburb, p.state, p.postcode));
        let base = format!("{} {st}, {tail}", p.number);
        let mut rule = |name: &'static str, q: String, ok: &dyn Fn(&Place) -> bool| {
            let k = sum.iter().position(|x| x.0 == name).unwrap_or_else(|| {
                sum.push((name, 0, vec![]));
                sum.len() - 1
            });
            sum[k].1 += 1;
            if let Some(p) = e.search(&q, 1).results.first()
                && !ok(p)
            {
                sum[k].2.push(format!("{q}\n        -> {} [{:?}] {:?}", p.address, p.confidence.unwrap(), p.notes));
            }
        };
        let noted = |p: &Place, s: &str| p.notes.iter().any(|n| n.to_uppercase().contains(&s.to_uppercase()));
        let unsure = |p: &Place| !sure(p) && !p.notes.is_empty();
        let hedged = |p: &Place, s: &str| p.confidence != Some(Confidence::Exact) && noted(p, s);
        rule("a letter no house has", format!("{}Q {st}, {tail}", a.num), &|p| unsure(p) || p.parts.number.contains('Q'));
        rule("a range that is not there", format!("{}-{} {st}, {tail}", a.num, a.num + 500), &|p| unsure(p));
        let top = street.iter().map(|x| x.num.max(x.last)).max().unwrap_or(0);
        rule("a number past the end", format!("{} {st}, {tail}", top + 1000), &|p| unsure(p));
        rule("a level that is not there", format!("Level 87, {base}"), &|p| hedged(p, "Level 87"));
        rule("a unit that is not there", format!("Unit 98765, {base}"), &|p| hedged(p, "98765"));
        rule("a unit and no number", format!("Unit 5 {st}, {tail}"), &|p| unsure(p) || p.parts.number == "5");
        rule("words before the number", format!("Zzyzx Qwfp, {base}"), &|p| hedged(p, "Zzyzx"));
        rule("words after the postcode", format!("{base} Zzyzx"), &|p| hedged(p, "Zzyzx") || hedged(p, "Suburb") || !sure(p));
        let other = if p.state == "WA" { ("VIC", "3000") } else { ("WA", "6000") };
        rule("another state", format!("{} {st}, {} {}", p.number, p.suburb, other.0), &|q| {
            !sure(q) && noted(q, "State") || q.parts.state == other.0
        });
        rule("a postcode of another state", format!("{} {st}, {} {}", p.number, p.suburb, other.1), &|q| {
            !sure(q) || q.parts.postcode == other.1
        });
        rule("a direction the street does not have", format!("{} {st} South, {tail}", p.number), &|p| {
            unsure(p) || p.parts.street.contains("South") || p.parts.suburb.contains("South") || noted(p, "Official")
        });
        if !p.lot.is_empty() {
            rule("a lot", format!("Lot {} {st}, {tail}", p.lot), &|q| q.parts.lot == p.lot && q.parts.street == p.street);
        }
        let same = |q: &Place, w: &Place| q.address == w.address && q.confidence == w.confidence;
        if let Some(w) = e.search(&base, 1).results.first() {
            for (name, q) in [
                ("upper case", base.to_uppercase()),
                ("lower case", base.to_lowercase()),
                ("no commas", base.replace(',', "")),
                ("extra spaces", format!("  {}  ", base.replace(' ', "   "))),
                ("Australia at the end", format!("{base}, Australia")),
                ("a full stop", format!("{base}.")),
            ] {
                rule(name, q, &|p| same(p, w));
            }
        }
        rule("the official address", base.clone(), &|q| sure(q) && q.parts.street == p.street && q.parts.suburb == p.suburb);
    }
    let mut bad = 0;
    for (name, n, v) in &sum {
        println!("{:>7} of {n}  {name}", n - v.len() as u32);
        bad += v.len();
        v.iter().take(3).for_each(|x| println!("      {x}"));
    }
    let all: u32 = sum.iter().map(|x| x.1).sum();
    println!("{bad} of {all} broke a rule");
    anyhow::ensure!((bad as f64) < all as f64 * 0.0005, "more than 1 in 2,000 broke a rule");
    Ok(())
}
