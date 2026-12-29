//! Reads a query as a landmark or business: a name ("Sydney Opera House"), or something and where it is
//! ("coles in tunstall square", "cafe near flinders street station").
use crate::{context::*, places::*, reverse::M_PER_UNIT, search::*, text::*};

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
/// Whether these words could name something to look for.
fn askable(pl: &Places, w: &[String]) -> bool {
    !w.is_empty() && !w.iter().all(|x| x.len() < 2) && !w.iter().any(|x| x.len() < 4 && !pl.knows(x))
}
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
        self.landmarks_in(q, limit, limit_pen, 0)
    }
    /// `depth` is 1 for the "coles in tunstall square" of "mcdonalds near the coles in tunstall square".
    pub fn landmarks_in(&self, q: &str, limit: usize, limit_pen: f32, depth: u8) -> Option<Answer> {
        let pl = self.places.as_ref()?;
        let raw: Vec<String> = tokens(q, true).into_iter().filter(|w| w != "/" && w != "-").take(24).collect();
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
        let mut cue = cues(&raw);
        let many = cue.len() > 2;
        // The place part of another search. Work here is multiplied by the cues out there.
        if depth > 0 && cue.len() > 2 {
            cue.drain(1..cue.len() - 1);
        }
        // "United Petroleum on Wallace Street": the last "on" with a road after it.
        let road = || cue.iter().rev().find(|c| c.rel == Rel::On && self.road(&raw[c.from..]).is_some());
        let clear = cue.iter().find(|c| c.strong).or_else(road);
        let known = hits.len();
        if let Some(c) = clear {
            // A clear cue is taken at its word: "near", "opposite", "corner of".
            let w = what(&raw[..c.end]);
            self.beside(pl, w, &raw[c.from..], Some(c.rel), 0.0, depth, &mut hits);
            // "cafe on Bourke St between Swanston and Elizabeth"
            if c.rel == Rel::Between
                && let Some(on) = cue.iter().find(|x| x.rel == Rel::On || x.rel == Rel::In)
                && on.end < c.end
                && let Some(b) = self.block(&raw[on.from..])
            {
                self.around(pl, what(&raw[..on.end]), &[b], Some(Rel::In), 0.0, &mut hits);
            }
            // "McDonald's in Melbourne near Flinders Street Station"
            if hits.is_empty()
                && let Some(x) = cue.iter().find(|x| x.end < c.end)
            {
                self.beside(pl, what(&raw[..x.end]), &raw[c.from..], Some(c.rel), 1.0, depth, &mut hits);
            }
        }
        if clear.is_none_or(|c| !c.strong && hits.len() == known) {
            let linked = cue.iter().any(|c| !matches!(c.rel, Rel::On | Rel::Then));
            for c in &cue {
                self.beside(pl, what(&raw[..c.end]), &raw[c.from..], Some(c.rel), 0.0, depth, &mut hits);
            }
            // Three cues or more is not a plain name.
            for k in (1..n.min(14)).filter(|k| !linked && !many && !cue.iter().any(|c| c.end == *k)) {
                self.beside(pl, &raw[..k], &raw[k..], None, 0.0, depth, &mut hits);
                self.beside(pl, &raw[k..], &raw[..k], None, 1.0, depth, &mut hits);
            }
        }
        // "Sydney Opera House 3000": the state and postcode typed count against a place that has others.
        let (st, pc) = tails(plain, false).iter().fold((None, None), |a, t| (a.0.or(t.1), a.1.or(t.2)));
        let st = st.filter(|_| raw.iter().any(|w| state(w) == st));
        for h in &mut hits {
            if st.is_some_and(|x| x != pl.spots[h.spot as usize].state) {
                h.pen += 8.0;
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
                p.confidence = Some(if ambiguous {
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
                let s = &pl.spots[h.spot as usize];
                if st.is_some_and(|x| x != s.state) {
                    p.notes.push(format!("State should be {}", p.parts.state));
                    p.confidence = p.confidence.map(|c| c.worst(Confidence::Medium));
                }
                if let Some(x) = pc.filter(|x| *x != s.pc && s.pc > 0) {
                    p.notes.push(format!("Postcode should be {}", p.parts.postcode));
                    if pc_state(x) != Some(s.state) {
                        p.confidence = p.confidence.map(|c| c.worst(Confidence::Medium));
                    }
                }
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
        let alias = p.matched.as_ref()?.suburb == Some(M::Alias) && !is_metro(&p.parts);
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

    /// Finds `what` around the places the text in `place` could mean.
    #[allow(clippy::too_many_arguments)]
    fn beside(&self, pl: &Places, what: &[String], place: &[String], rel: Option<Rel>, extra: f32, depth: u8, hits: &mut Vec<Hit>) {
        let w = words(&what.join(" "));
        if place.is_empty() || !askable(pl, &w) {
            return;
        }
        // Only where a cue says so: every split of a plain name comes through here.
        let said = !matches!(rel, None | Some(Rel::Then));
        if said
            && rel != Some(Rel::Between)
            && let Some(r) = self.road(place)
        {
            self.along(pl, &w, &r, rel, extra, hits);
            return;
        }
        let at = self.anchors(pl, place, rel.unwrap_or(Rel::In), if said { depth } else { 1 });
        self.around(pl, what, &at, rel, extra, hits);
    }
    /// The places on a road, or near it.
    fn along(&self, pl: &Places, w: &[String], r: &Road, rel: Option<Rel>, extra: f32, hits: &mut Vec<Hit>) {
        let near = rel == Some(Rel::Near);
        let on = format!(" {},", r.name);
        for f in pl.fits(w, |_| true) {
            let s = &pl.spots[f.spot as usize];
            let Some(d) = r.metres(s) else { continue };
            let there = pl.street_address(f.spot).is_some_and(|a| a.0.contains(&on));
            // Its own address on another street beats being close to this one.
            let d = if there { 0.0 } else { (d - s.reach as f64).max(0.0) + if pl.street_address(f.spot).is_some() { 30.0 } else { 0.0 } };
            if d > if near { 300.0 } else { 80.0 } {
                continue;
            }
            let known =
                (1.0 - s.rank as f32 / 100.0) * if f.kind_only { 0.5 } else { 4.0 } + if f.kind_only && rel.is_none() { 2.5 } else { 0.0 };
            hits.push(Hit {
                spot: f.spot,
                pen: 4.5 + extra + f.pen + r.pen + (d / 40.0) as f32 + known,
                sure: (f.left <= 1 || f.kind_only) && !f.typo && (there || near),
                typo: f.typo,
                note: Some(if d < 60.0 { format!("On {}", r.name) } else { format!("{} from {}", metres(d), r.name) }),
            });
        }
    }
    fn around(&self, pl: &Places, what: &[String], at: &[Anchor], rel: Option<Rel>, extra: f32, hits: &mut Vec<Hit>) {
        let w = words(&what.join(" "));
        if at.is_empty() || !askable(pl, &w) {
            return;
        }
        let near = matches!(rel, Some(Rel::Near | Rel::Between));
        let close =
            |s: &Spot| at.iter().any(|c| (c.lat * 1e7 - s.lat as f64).abs() * M_PER_UNIT < c.reach && apart(c.lat, c.lon, s) < c.reach);
        for f in pl.fits(&w, close) {
            let s = &pl.spots[f.spot as usize];
            for c in at {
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
                let known = (1.0 - s.rank as f32 / 100.0) * if f.kind_only { 0.5 } else { 4.0 }
                    + if f.kind_only && rel.is_none() { 2.5 } else { 0.0 };
                let note = match &c.suburb {
                    Some(_) if inside => None,
                    _ if c.whole && inside => Some(c.name.clone()),
                    _ if inside && d < c.here && !near => Some(format!("At {}", c.name)),
                    _ if c.whole => Some(format!("{} from the midpoint", metres(d))),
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
