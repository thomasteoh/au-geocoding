//! Reads a query as a landmark or business: a name ("Sydney Opera House"), or something and where it is
//! ("coles in tunstall square", "cafe near flinders street station").
use crate::{places::*, reverse::M_PER_UNIT, search::*, text::*};

/// A place that answers the query. Lower penalties are better, on the same scale as addresses.
struct Hit {
    spot: u32,
    pen: f32,
    sure: bool,
    typo: bool,
    note: Option<String>,
}
/// Words that make "Melbourne Airport" the airport and not the suburb named after it.
const SITES: &[&str] = &["AIRPORT", "HOSPITAL", "STATION", "UNIVERSITY", "ZOO", "STADIUM"];
/// Somewhere to look around.
struct Spot0 {
    lat: f64,
    lon: f64,
    /// Inside this many metres counts as being there.
    here: f64,
    /// The furthest to look.
    reach: f64,
    pen: f32,
    name: String,
    suburb: Option<(String, String)>,
}
const LINKS: &[&[&str]] = &[
    &["CLOSE", "TO"],
    &["NEXT", "TO"],
    &["NEAREST", "TO"],
    &["NEAR", "TO"],
    &["NEAR"],
    &["IN"],
    &["AT"],
    &["BY"],
    &["INSIDE"],
    &["WITHIN"],
    &["AROUND"],
    &["OPPOSITE"],
    &["ON"],
    &[","],
];
fn unasked(pl: &Places, s: &Spot, w: &[String]) -> bool {
    pl.kinds.get(s.kind as u32) == "train station" && !w.iter().any(|x| x == "STATION" || x == "TRAIN")
}
fn apart(la: f64, lo: f64, s: &Spot) -> f64 {
    let y = la * 1e7 - s.lat as f64;
    let x = (lo * 1e7 - s.lon as f64) * la.to_radians().cos();
    x.hypot(y) * M_PER_UNIT
}
fn metres(m: f64) -> String {
    if m < 1000.0 { format!("{:.0} m", (m / 10.0).round() * 10.0) } else { format!("{:.1} km", m / 1000.0) }
}

impl Engine {
    /// The places that fit, if they fit better than `limit_pen`, the best that reading it as an address could do.
    pub fn landmarks(&self, q: &str, limit: usize, limit_pen: f32) -> Option<Answer> {
        let pl = self.places.as_ref()?;
        let raw: Vec<String> = tokens(q, true).into_iter().filter(|w| w != "/" && w != "-").take(14).collect();
        let mut hits: Vec<Hit> = vec![];
        let far_down = |s: &Spot| 1.0 - s.rank as f32 / 100.0;

        // The whole text as a name, perhaps with a state or postcode after it.
        let plain: Vec<String> = raw.iter().filter(|w| *w != ",").cloned().collect();
        for (w, st, pc) in tails(plain.clone(), false) {
            let cut = if w.len() < plain.len() { 2.5 } else { 0.0 };
            let w = words(&w.join(" "));
            if w.is_empty() {
                continue;
            }
            for f in pl.fits(&w, |s| st.is_none_or(|x| x == s.state)).into_iter().filter(|f| !f.kind_only).take(200) {
                let s = &pl.spots[f.spot as usize];
                // "Ballarat" is the city; its station has to be asked for.
                let unasked = unasked(pl, s, &w);
                let pen = 2.0
                    + cut
                    + if unasked { 16.0 } else { 0.0 }
                    + f.pen
                    + far_down(s) * 6.0
                    + if pc.is_some_and(|p| p != s.pc) { 4.0 } else { 0.0 };
                hits.push(Hit { spot: f.spot, pen, sure: f.whole && !f.typo, typo: f.typo, note: None });
            }
        }
        // Something, and where it is.
        let n = raw.len();
        let link = |k: usize| LINKS.iter().find(|l| raw[k..].len() > l.len() && raw[k..].iter().zip(**l).all(|(a, b)| a == b));
        let linked = (1..n).any(|k| link(k).is_some_and(|l| l[0] != "ON" && l[0] != ","));
        for k in 1..n {
            let l = link(k);
            if linked && l.is_none() {
                continue;
            }
            let skip = l.map_or(0, |l| l.len());
            let near = l.is_some_and(|l| matches!(l[0], "NEAR" | "CLOSE" | "NEAREST" | "AROUND" | "BY"));
            self.beside(pl, &raw[..k], &raw[k + skip..], near, l.is_some(), 0.0, &mut hits);
            if l.is_none() {
                self.beside(pl, &raw[k..], &raw[..k], false, false, 1.0, &mut hits);
            }
        }
        hits.retain(|h| h.pen < limit_pen.min(20.0));
        hits.sort_by(|a, b| a.pen.total_cmp(&b.pen).then(a.spot.cmp(&b.spot)));
        let mut seen = vec![];
        hits.retain(|h| {
            let new = seen.len() < 60 && !seen.contains(&h.spot);
            seen.push(h.spot);
            new
        });
        let first = hits.first()?;
        let s0 = &pl.spots[first.spot as usize];
        let rival = |h: &Hit| {
            let s = &pl.spots[h.spot as usize];
            h.pen < first.pen + 2.5 && apart(s0.lat as f64 / 1e7, s0.lon as f64 / 1e7, s) > 60.0 + s0.reach as f64 + s.reach as f64
        };
        // Not a rival: one drawn twice, or a far lesser place of the same name.
        let rival = |h: &Hit| {
            let s = &pl.spots[h.spot as usize];
            let twin = s.name == s0.name && apart(s0.lat as f64 / 1e7, s0.lon as f64 / 1e7, s) < 500.0;
            rival(h) && !twin && !(first.note.is_none() && s0.rank >= s.rank.saturating_add(20))
        };
        let ambiguous = hits[1..].iter().any(rival);
        let results = hits
            .iter()
            .take(limit)
            .map(|h| {
                let mut p = self.spot(pl, h.spot);
                p.confidence = Some(if ambiguous && h.pen < first.pen + 2.5 {
                    Confidence::Low
                } else if h.sure && h.pen < 12.0 {
                    Confidence::High
                } else {
                    Confidence::Medium
                });
                if h.typo {
                    p.notes.push(format!("Read as {}", pl.names.get(pl.spots[h.spot as usize].name)));
                }
                p.notes.extend(h.note.clone());
                p
            })
            .collect();
        Some(Answer { status: if ambiguous { Status::Ambiguous } else { Status::Ok }, results })
    }

    /// The landmark a suburb's name really refers to: one with exactly this name, when the suburb is only
    /// another name for a different one ("Darling Harbour") or was named after the site ("Melbourne Airport").
    pub fn better_than_suburb(&self, q: &str, a: &Answer) -> Option<Place> {
        let pl = self.places.as_ref()?;
        let p = a.results.first().filter(|p| p.kind == "suburb")?;
        let alias = p.matched.as_ref()?.suburb == Some(M::Alias);
        let (w, st, _) = tails(tokens(q, false), false).swap_remove(0);
        let w = words(&w.join(" "));
        if !alias && !w.iter().any(|x| SITES.contains(&x.as_str())) {
            return None;
        }
        let here = STATES.iter().position(|s| *s == p.parts.state)? as u8;
        let f = pl
            .fits(&w, |s| s.rank >= if alias { 25 } else { 40 } && s.state == st.unwrap_or(here))
            .into_iter()
            .find(|f| f.whole && !f.typo && f.pen < 1.5 && !unasked(pl, &pl.spots[f.spot as usize], &w))?;
        let mut o = self.spot(pl, f.spot);
        o.confidence = Some(Confidence::High);
        Some(o)
    }

    fn beside(&self, pl: &Places, what: &[String], place: &[String], near: bool, linked: bool, extra: f32, hits: &mut Vec<Hit>) {
        let w = words(&what.join(" "));
        if w.is_empty() || place.is_empty() || w.iter().all(|x| x.len() < 2) || w.iter().any(|x| x.len() < 4 && !pl.knows(x)) {
            return;
        }
        let text = place.join(" ");
        let mut at: Vec<Spot0> = vec![];
        for f in pl.fits(&words(&text), |_| true).iter().filter(|f| !f.kind_only && f.pen < 6.0).take(40) {
            let s = &pl.spots[f.spot as usize];
            // "Richmond" the cafe is not what anyone means by "in Richmond".
            if s.rank < 15 && !near && s.reach < 40 {
                continue;
            }
            let here = s.reach as f64 + 60.0;
            at.push(Spot0 {
                lat: s.lat as f64 / 1e7,
                lon: s.lon as f64 / 1e7,
                here,
                reach: here + if near { 1000.0 } else { 300.0 },
                pen: f.pen * 0.6 + (1.0 - s.rank as f32 / 100.0) * 5.0,
                name: pl.names.get(s.name).into(),
                suburb: None,
            });
        }
        at.sort_by(|a, b| a.pen.total_cmp(&b.pen));
        at.truncate(6);
        let (a, pen) = self.addresses(&text, 5);
        if pen < 13.5 {
            let all = a.status == Status::Ambiguous;
            for (i, p) in a.results.into_iter().take(if all { 5 } else { 1 }).enumerate() {
                let here = match (p.kind, p.bounds) {
                    ("suburb", Some([w, s, e, n])) if !is_metro(&p.parts) => ((n - s).max((e - w) * 0.8) * 55_000.0).clamp(1200.0, 6000.0),
                    ("suburb", _) => 9000.0,
                    ("postcode", _) => 5000.0,
                    ("street", _) => 500.0,
                    _ => 120.0,
                };
                at.push(Spot0 {
                    lat: p.location.lat,
                    lon: p.location.lon,
                    here,
                    reach: here + if near { 1500.0 } else { 300.0 },
                    pen: pen * 0.6 + i as f32 * 0.4,
                    suburb: (p.kind == "suburb").then(|| (p.parts.suburb.clone(), p.parts.state.clone())),
                    name: p.address,
                });
            }
        }
        if at.is_empty() {
            return;
        }
        let close =
            |s: &Spot| at.iter().any(|c| (c.lat * 1e7 - s.lat as f64).abs() * M_PER_UNIT < c.reach && apart(c.lat, c.lon, s) < c.reach);
        for f in pl.fits(&w, close) {
            let s = &pl.spots[f.spot as usize];
            for c in &at {
                let d = apart(c.lat, c.lon, s);
                if d > c.reach {
                    continue;
                }
                let inside = match &c.suburb {
                    Some((l, st)) => pl.subs.get(s.suburb) == l && STATES[s.state as usize] == st,
                    None => d <= c.here,
                };
                // In a suburb all are equal; around a landmark the closest is wanted.
                let off = if inside && c.suburb.is_some() { 0.0 } else { (d / c.reach) as f32 * 3.0 + if inside { 0.0 } else { 1.5 } };
                let known =
                    (1.0 - s.rank as f32 / 100.0) * if f.kind_only { 0.5 } else { 4.0 } + if f.kind_only && !linked { 2.5 } else { 0.0 };
                let note = match &c.suburb {
                    Some(_) if inside => None,
                    _ if inside && d < c.here && !near => Some(format!("At {}", c.name)),
                    _ => Some(format!("{} from {}", metres(d), c.name)),
                };
                hits.push(Hit {
                    spot: f.spot,
                    pen: 4.5 + extra + f.pen + c.pen + off + known,
                    sure: (f.left <= 1 || f.kind_only) && !f.typo && (inside || near),
                    typo: f.typo,
                    note,
                });
            }
        }
    }

    pub fn spot(&self, pl: &Places, i: u32) -> Place {
        let s = &pl.spots[i as usize];
        let parts = Parts {
            suburb: pl.subs.get(s.suburb).into(),
            state: STATES[s.state as usize].into(),
            postcode: if s.pc > 0 { format!("{:04}", s.pc) } else { String::new() },
            ..Default::default()
        };
        let mut p = Self::blank("place", LatLon { lat: s.lat as f64 / 1e7, lon: s.lon as f64 / 1e7 }, "place", parts);
        let (mut name, kind) = (pl.names.get(s.name).to_string(), pl.kinds.get(s.kind as u32));
        // The map calls it "Flinders Street", which reads as the street.
        if kind == "train station" && !name.to_lowercase().contains("station") {
            name.push_str(" Station");
        }
        p.address = format!("{name}, {}", self.line(&p.parts));
        p.name = Some(name);
        p.category = Some(kind.into());
        if let Some((a, by)) = pl.street_address(i) {
            (p.street_address, p.address_source) = (Some(a.into()), Some(by.into()));
        }
        p.source = Some(pl.source(i).into());
        p.nearest_address = self.reverse(p.location.lat, p.location.lon, 1, 200.0 + s.reach as f64).pop().map(|a| a.address);
        p.osm_id = (s.osm & 3 < 3).then(|| format!("{}/{}", ["node", "way", "relation"][(s.osm & 3) as usize], s.osm >> 2));
        p
    }
}
