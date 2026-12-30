//! Reads where something is from what it is near: "Woolworths near the corner of Blackburn Rd and Doncaster Rd",
//! "the McDonald's opposite the Coles in Tunstall Square", "cafe on Bourke St between Swanston and Elizabeth".
use crate::{places::*, reverse::M_PER_UNIT, search::*, text::*};
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rel {
    /// Close by, the closer the better.
    Near,
    /// Inside it, or at it.
    In,
    /// Along a street.
    On,
    Between,
    /// A comma, which may mean any of these.
    Then,
}
/// Longest first where one starts another.
const PHRASES: &[(&str, Rel)] = &[
    ("ACROSS THE ROAD FROM", Rel::Near),
    ("ACROSS THE STREET FROM", Rel::Near),
    ("OVER THE ROAD FROM", Rel::Near),
    ("DOWN THE ROAD FROM", Rel::Near),
    ("UP THE ROAD FROM", Rel::Near),
    ("DOWN THE STREET FROM", Rel::Near),
    ("UP THE STREET FROM", Rel::Near),
    ("AROUND THE CORNER FROM", Rel::Near),
    ("ROUND THE CORNER FROM", Rel::Near),
    ("WITHIN WALKING DISTANCE OF", Rel::Near),
    ("WITHIN WALKING DISTANCE FROM", Rel::Near),
    ("WALKING DISTANCE OF", Rel::Near),
    ("WALKING DISTANCE FROM", Rel::Near),
    ("WALKING DISTANCE TO", Rel::Near),
    ("NOT FAR FROM", Rel::Near),
    ("IN FRONT OF", Rel::Near),
    ("NEXT DOOR TO", Rel::Near),
    ("ACROSS FROM", Rel::Near),
    ("ADJACENT TO", Rel::Near),
    ("OPPOSITE TO", Rel::Near),
    ("CLOSEST TO", Rel::Near),
    ("NEAREST TO", Rel::Near),
    ("NEARBY TO", Rel::Near),
    ("CLOSE TO", Rel::Near),
    ("NEXT TO", Rel::Near),
    ("NEAR TO", Rel::Near),
    ("CLOSE BY", Rel::Near),
    ("OPPOSITE", Rel::Near),
    ("BESIDE", Rel::Near),
    ("BEHIND", Rel::Near),
    ("NEARBY", Rel::Near),
    ("NEAR", Rel::Near),
    ("BETWEEN", Rel::Between),
    ("AROUND", Rel::Near),
    ("BY", Rel::Near),
    ("INSIDE", Rel::In),
    ("WITHIN", Rel::In),
    ("IN", Rel::In),
    ("AT", Rel::In),
    ("ALONG", Rel::On),
    ("ON", Rel::On),
    (",", Rel::Then),
];
fn is_corner(w: &str) -> bool {
    matches!(w, "CORNER" | "CNR" | "CRN" | "INTERSECTION" | "JUNCTION")
}
fn joins(w: &String) -> bool {
    w == "AND" || w == "/"
}
/// Words around the thing itself that say nothing about it: "where is the ... that is".
fn filler(w: &str) -> bool {
    matches!(
        w,
        "THE"
            | "A"
            | "THAT"
            | "IS"
            | "THATS"
            | "WHICH"
            | "LOCATED"
            | "SITUATED"
            | "RIGHT"
            | "JUST"
            | "DIRECTLY"
            | "WHERE"
            | "FIND"
            | "WHERES"
    )
}

/// "what" is t[..end], and where it is starts at t[from].
#[derive(Clone, Copy, Debug)]
pub struct Cue {
    pub end: usize,
    pub from: usize,
    pub rel: Rel,
    /// Hardly ever part of a name.
    pub strong: bool,
}
pub fn cues(t: &[String]) -> Vec<Cue> {
    let mut o = vec![];
    let mut k = 1;
    let near_to = matches!(t.first().map(String::as_str), Some("NEAREST" | "CLOSEST"))
        || t.first().is_some_and(|w| w == "THE") && matches!(t.get(1).map(String::as_str), Some("NEAREST" | "CLOSEST"));
    while k < t.len() {
        let hit = PHRASES.iter().find_map(|(p, r)| {
            let n = p.split(' ').count();
            (t.len() > k + n && p.split(' ').zip(&t[k..]).all(|(a, b)| a == b)).then_some((n, *p, *r))
        });
        let mut c = match hit {
            Some((n, p, rel)) => {
                let strong = match rel {
                    Rel::Near => !matches!(p, "AROUND" | "BY"),
                    Rel::Between => t[k + n..].iter().any(joins),
                    _ => false,
                };
                Cue { end: k, from: k + n, rel, strong }
            }
            None if near_to && k > 1 && t[k] == "TO" && k + 1 < t.len() => Cue { end: k, from: k + 1, rel: Rel::Near, strong: true },
            None if is_corner(&t[k]) && t[k..].iter().any(joins) => Cue { end: k, from: k, rel: Rel::In, strong: true },
            None => {
                k += 1;
                continue;
            }
        };
        while c.from + 1 < t.len() && t[c.from] == "THE" {
            c.from += 1;
        }
        k = c.from.max(k + 1);
        // "at the corner of": the corner belongs to the place, and is not another cue.
        if is_corner(&t[c.from]) && t[c.from..].iter().any(joins) {
            c.strong = true;
            while k < t.len() && (is_corner(&t[k]) || matches!(t[k].as_str(), "OF" | "THE" | "BETWEEN" | "WITH")) {
                k += 1;
            }
        }
        o.push(c);
    }
    o.retain(|c| t[..c.end].iter().any(|w| !filler(w) && !is_corner(w) && !matches!(w.as_str(), "," | "OF")));
    // Each cue is a search of its own, and real text has one or two.
    if o.len() > 4 {
        o.drain(2..o.len() - 2);
    }
    o
}
/// The thing asked for, without the words around it.
pub fn what(t: &[String]) -> &[String] {
    let lead = |w: &String| filler(w) || w == "NEAREST" || w == "CLOSEST" || w == ",";
    let a = t.iter().position(|w| !lead(w)).unwrap_or(t.len());
    let b = t.iter().rposition(|w| !filler(w) && w != ",").map_or(a, |x| x + 1);
    &t[a..b.max(a)]
}

/// Somewhere to look around.
pub struct Anchor {
    pub lat: f64,
    pub lon: f64,
    /// Inside this many metres counts as being there.
    pub here: f64,
    /// The furthest to look.
    pub reach: f64,
    pub pen: f32,
    pub name: String,
    pub suburb: Option<(String, String)>,
    /// `name` says it all, as in "Between A and B", for anything inside.
    pub whole: bool,
}
/// The houses of some streets, to measure how far a place is from the road and not from its middle.
pub struct Road {
    pub name: String,
    pub pen: f32,
    grid: FxHashMap<(i32, i32), Vec<(i32, i32)>>,
}
const CELL: i32 = 30_000;
impl Road {
    pub fn metres(&self, s: &Spot) -> Option<f64> {
        let cos = (s.lat as f64 / 1e7).to_radians().cos();
        let (a, b) = (s.lat.div_euclid(CELL), s.lon.div_euclid(CELL));
        let near = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (a + y, b + x)));
        near.filter_map(|c| self.grid.get(&c))
            .flatten()
            .map(|p| ((p.0 - s.lat) as f64).hypot((p.1 - s.lon) as f64 * cos) * M_PER_UNIT)
            .min_by(f64::total_cmp)
    }
}

impl Engine {
    /// The road this text names, everywhere it goes. A street type is needed: "Coles in Doncaster" is a suburb.
    pub fn road(&self, text: &[String]) -> Option<Road> {
        let d = &self.d;
        let clean: Vec<String> = text.iter().filter(|w| !matches!(w.as_str(), "," | "/" | "-")).cloned().collect();
        let mut best: Option<(f32, Vec<u32>)> = None;
        for (w, st, pc) in tails(clean, false) {
            let mut take = |pen: f32, v: Vec<u32>| {
                if !v.is_empty() && best.as_ref().is_none_or(|b| pen < b.0) {
                    best = Some((pen, v));
                }
            };
            let typed = |w: &[String]| self.typed_street(w);
            if let Some((n, typ)) = typed(&w) {
                let ok = |l: u32| st.is_none_or(|s| s == d.locs[l as usize].state) && pc.is_none_or(|p| self.in_postcode(l, p));
                take(
                    1.5,
                    self.named(n).filter(|k| k.typ == typ && ok(k.loc)).map(|k| k.street).filter(|s| !d.houses(*s).is_empty()).collect(),
                );
            }
            for l in self.suburbs(&w) {
                let p = l.pen + self.region(l.loc, st, pc, &mut Match::default());
                if l.start > 1
                    && p < 6.0
                    && let Some((n, typ)) = typed(&w[..l.start])
                {
                    take(
                        p * 0.2,
                        self.keys_named(l.loc, n)
                            .iter()
                            .filter(|k| k.typ == typ)
                            .map(|k| k.street)
                            .filter(|s| !d.houses(*s).is_empty())
                            .collect(),
                    );
                }
            }
        }
        let (pen, mut v) = best?;
        v.sort_unstable();
        v.dedup();
        let mut grid: FxHashMap<(i32, i32), Vec<(i32, i32)>> = FxHashMap::default();
        for s in &v {
            let h = d.houses(*s);
            for a in h.iter().step_by(h.len() / 300 + 1) {
                grid.entry((a.lat.div_euclid(CELL), a.lon.div_euclid(CELL))).or_default().push((a.lat, a.lon));
            }
        }
        Some(Road { name: self.street_text(&d.streets[v[0] as usize]), pen, grid })
    }
    /// A street name and type, spelt right.
    fn typed_street(&self, w: &[String]) -> Option<(u32, u16)> {
        self.street_readings(w)
            .iter()
            .find(|r| r.pen <= 1.0 && r.extra.is_empty())
            .and_then(|r| Some((self.d.names.find(&r.text)?, r.typ?)))
    }

    /// Where these two streets meet, when no suburb was given: every place in the country they do.
    pub fn corners_anywhere(&self, a: &[String], b: &[String], wide: bool) -> Vec<Place> {
        let d = &self.d;
        let mut found: Vec<(i64, u32, u32)> = vec![];
        for (b, st, pc) in tails(b.to_vec(), false) {
            let (Some(x), Some(y)) = (self.typed_street(a), self.typed_street(&b)) else { continue };
            if x == y {
                continue;
            }
            let list = |(n, typ): (u32, u16)| {
                let ok = |l: u32| st.is_none_or(|s| s == d.locs[l as usize].state) && pc.is_none_or(|p| self.in_postcode(l, p));
                let mut v: Vec<u32> = self.named(n).filter(|k| k.typ == typ && ok(k.loc)).map(|k| k.street).collect();
                v.sort_unstable();
                v.dedup();
                v
            };
            let (x, mut y) = (list(x), list(y));
            y.sort_by_key(|s| d.streets[*s as usize].lat);
            let far = 700_000i64; // about 8 km between the middles
            let mut pairs = vec![];
            for i in &x {
                let u = &d.streets[*i as usize];
                let from = y.partition_point(|s| (d.streets[*s as usize].lat as i64) < u.lat as i64 - far);
                for j in &y[from..] {
                    let v = &d.streets[*j as usize];
                    if v.lat as i64 > u.lat as i64 + far {
                        break;
                    }
                    if (v.lon as i64 - u.lon as i64).abs() < far {
                        pairs.push(((v.lat as i64 - u.lat as i64).pow(2) + (v.lon as i64 - u.lon as i64).pow(2), *i, *j));
                    }
                }
            }
            pairs.sort_unstable();
            for (_, i, j) in pairs.into_iter().take(80) {
                if let Some((m, at)) = self.gap(i, j)
                    && m < (if wide { 11_000i64 } else { 6_000 }).pow(2)
                {
                    found.push((m, at, j));
                }
            }
            if !found.is_empty() {
                break;
            }
        }
        found.sort_unstable();
        let mut o: Vec<Place> = vec![];
        for (_, at, j) in found {
            let p = self.corner_at(at, j, 4.0);
            // One crossing can sit on the edge of several suburbs.
            let same = |q: &Place| (q.location.lat - p.location.lat).abs() < 0.01 && (q.location.lon - p.location.lon).abs() < 0.012;
            if !o.iter().any(same) && o.len() < 8 {
                o.push(p);
            }
        }
        o
    }

    /// The places the words after a cue could mean.
    pub fn anchors(&self, pl: &Places, place: &[String], rel: Rel, depth: u8) -> Vec<Anchor> {
        let near = rel == Rel::Near;
        let text = place.join(" ");
        let mut at: Vec<Anchor> = vec![];
        if rel == Rel::Between {
            at.extend(self.between(pl, place, depth));
            return at;
        }
        let crossing = if place.iter().any(joins) { self.corners(place, true) } else { Default::default() };
        if crossing.is_empty() {
            for f in pl.fits(&words(&text), |_| true).iter().filter(|f| !f.kind_only && f.pen < 6.0).take(40) {
                let s = &pl.spots[f.spot as usize];
                // "Richmond" the cafe is not what anyone means by "in Richmond".
                if s.rank < 15 && !near && s.reach < 40 {
                    continue;
                }
                let here = s.reach as f64 + 60.0;
                at.push(Anchor {
                    lat: s.lat as f64 / 1e7,
                    lon: s.lon as f64 / 1e7,
                    here,
                    reach: here + if near { 1000.0 } else { 300.0 },
                    pen: f.pen * 0.6 + (1.0 - s.rank as f32 / 100.0) * 5.0,
                    name: pl.names.get(s.name).into(),
                    suburb: None,
                    whole: false,
                });
            }
        }
        // A place that is itself described by where it is: "the Coles in Tunstall Square", "Harmony Park, Coburg".
        if depth == 0 && crossing.is_empty() && (at.iter().all(|a| a.pen > 6.0) || !cues(place).is_empty()) {
            for (i, p) in self.landmarks_in(&text, 3, 16.0, 1).into_iter().flat_map(|a| a.results).enumerate() {
                at.push(Anchor {
                    lat: p.location.lat,
                    lon: p.location.lon,
                    here: 100.0,
                    reach: if near { 1100.0 } else { 300.0 },
                    pen: 1.0 + i as f32 * 2.0,
                    name: p.address,
                    suburb: None,
                    whole: false,
                });
            }
        }
        at.sort_by(|a, b| a.pen.total_cmp(&b.pen));
        at.truncate(6);
        let (a, pen) =
            if crossing.is_empty() { self.addresses(&text, 5) } else { (Answer { status: Status::Ambiguous, results: crossing }, 0.0) };
        // "Westfield Doncaster" could be Westfield Drive, but nobody said Drive.
        let guess = |p: &Place| p.kind == "street" && p.matched.as_ref().is_some_and(|m| matches!(m.street_type, None | Some(M::Inferred)));
        let pen = pen + if !at.is_empty() && a.results.first().is_some_and(guess) { 9.0 } else { 0.0 };
        if pen < 13.5 {
            let all = a.status == Status::Ambiguous;
            for (i, p) in a.results.into_iter().take(if all { 8 } else { 1 }).enumerate() {
                let here = match (p.kind, p.bounds) {
                    ("suburb", Some([w, s, e, n])) if !is_metro(&p.parts) => ((n - s).max((e - w) * 0.8) * 55_000.0).clamp(1200.0, 6000.0),
                    ("suburb", _) => 9000.0,
                    ("postcode", _) => 5000.0,
                    ("street", _) => 500.0,
                    _ => 120.0,
                };
                at.push(Anchor {
                    lat: p.location.lat,
                    lon: p.location.lon,
                    here,
                    reach: here + if near { 1500.0 } else { 300.0 },
                    pen: pen * 0.6 + i as f32 * 0.4,
                    suburb: (p.kind == "suburb").then(|| (p.parts.suburb.clone(), p.parts.state.clone())),
                    whole: false,
                    name: p.address,
                });
            }
        }
        at
    }

    /// "between A and B": the ground around the line from one to the other.
    fn between(&self, pl: &Places, t: &[String], depth: u8) -> Option<Anchor> {
        // "between Blackburn Rd and Doncaster Rd" is where they cross, if they do.
        if let Some(p) = self.corners(t, true).into_iter().next() {
            return Some(Anchor {
                lat: p.location.lat,
                lon: p.location.lon,
                here: 120.0,
                reach: 1600.0,
                pen: 0.5,
                name: p.address,
                suburb: None,
                whole: false,
            });
        }
        let k = t.iter().position(joins)?;
        if k == 0 || k + 1 >= t.len() || depth > 1 {
            return None;
        }
        let (a, b) = (self.anchors(pl, &t[..k], Rel::Near, 1), self.anchors(pl, &t[k + 1..], Rel::Near, 1));
        // Of all the places with these names, the pair that is closest together.
        let mut best: Option<(f64, f32, &Anchor, &Anchor)> = None;
        for x in &a {
            for y in &b {
                let cos = x.lat.to_radians().cos();
                let m = (x.lat - y.lat).hypot((x.lon - y.lon) * cos) * 111_200.0;
                let pen = x.pen + y.pen + (m / 2000.0) as f32;
                if m > 20.0 && m < 30_000.0 && best.is_none_or(|z| pen < z.1) {
                    best = Some((m, pen, x, y));
                }
            }
        }
        let (m, _, x, y) = best?;
        Some(Anchor {
            lat: (x.lat + y.lat) / 2.0,
            lon: (x.lon + y.lon) / 2.0,
            here: m / 2.0 + 50.0,
            reach: m / 2.0 + 300.0,
            pen: (x.pen + y.pen) * 0.5,
            name: format!("Between {} and {}", x.name, y.name),
            suburb: None,
            whole: true,
        })
    }

    /// "Bourke St between Swanston and Elizabeth": the block between two corners.
    pub fn block(&self, t: &[String]) -> Option<Anchor> {
        let k = t.iter().position(|w| w == "BETWEEN")?;
        let j = k + t[k..].iter().position(joins)?;
        let (road, a, b) = (&t[..k], &t[k + 1..j], &t[j + 1..]);
        if road.is_empty() || a.is_empty() || b.is_empty() {
            return None;
        }
        let with = |x: &[String], tail: &str| {
            let s = format!("{} AND {} {tail}", road.join(" "), x.join(" "));
            self.corners(&tokens(&s, true), true).into_iter().next()
        };
        // The suburb, if there is one, comes last and goes for both corners.
        let q = with(b, "")?;
        let p = with(a, &format!("{} {}", q.parts.suburb, q.parts.state))?;
        let cos = p.location.lat.to_radians().cos();
        let m = (p.location.lat - q.location.lat).hypot((p.location.lon - q.location.lon) * cos) * 111_200.0;
        let (on, x) = p.parts.street.split_once(" & ")?;
        let name = format!("On {on} between {x} and {}", q.parts.street.split_once(" & ")?.1);
        (m < 5000.0).then(|| Anchor {
            lat: (p.location.lat + q.location.lat) / 2.0,
            lon: (p.location.lon + q.location.lon) / 2.0,
            here: m / 2.0 + 30.0,
            reach: m / 2.0 + 60.0,
            pen: 0.0,
            name,
            suburb: None,
            whole: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn split(q: &str) -> Option<(String, String, Rel)> {
        let t = tokens(q, true);
        cues(&t).into_iter().find(|c| c.strong).map(|c| (what(&t[..c.end]).join(" "), t[c.from..].join(" "), c.rel))
    }
    #[test]
    fn splits_at_the_cue() {
        let is = |q: &str, a: &str, b: &str, r: Rel| assert_eq!(split(q), Some((a.into(), b.into(), r)), "{q}");
        is("Woolworths near the intersection between A Rd and B Rd", "WOOLWORTHS", "INTERSECTION BETWEEN A RD AND B RD", Rel::Near);
        is("bank at the corner of A St & B St", "BANK", "CORNER OF A ST AND B ST", Rel::In);
        is("Woolworths cnr A Rd / B Rd", "WOOLWORTHS", "CNR A RD / B RD", Rel::In);
        is("pharmacy around the corner from Box Hill Hospital", "PHARMACY", "BOX HILL HOSPITAL", Rel::Near);
        is("the McDonald's that's across the road from the Coles", "MCDONALDS", "COLES", Rel::Near);
        is("nearest pharmacy to Box Hill Hospital", "PHARMACY", "BOX HILL HOSPITAL", Rel::Near);
        is("cafe between A and B", "CAFE", "A AND B", Rel::Between);
        for q in [
            "The Corner Hotel",
            "corner of A St and B St",
            "near Coles",
            "Corner Store Richmond",
            "intersection between A Rd and B Rd",
            "Coles in Tunstall Square",
        ] {
            assert_eq!(split(q), None, "{q}");
        }
    }
}
