//! Address search. The text is not parsed up front: every way of reading it as
//! number, street and suburb is checked against the data, and the reading that
//! needs the fewest corrections wins. Lookups take microseconds, so this is cheap.
use crate::{
    file::*,
    places::{Places, plain, words},
    reverse::{M_PER_UNIT, Near},
    text::*,
};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::Serialize;

pub struct Engine {
    pub d: Data,
    abbr: FxHashMap<&'static str, u16>,
    loc_letters: Vec<u32>,
    /// Addresses in current use, which leaves out the retired ones.
    pub current: usize,
    pub places: Option<Places>,
}
/// Which letters a name has. Names whose letters differ too much cannot be two edits apart.
fn letters(s: &str) -> u32 {
    s.bytes().fold(0, |a, b| a | 1 << (b & 31))
}

/// The numbered part of an address, as typed.
#[derive(Default, Clone, Debug, PartialEq)]
struct Head {
    unit: String,
    level: u32,
    lot: String,
    num: u32,
    sfx: String,
    last: u32,
    last_sfx: String,
    po_box: bool,
    pc: Option<u16>,
    /// REAR, BASEMENT and the like.
    spot: Vec<String>,
    /// "36 1/2"
    half: bool,
    /// Words before the number that were passed over.
    skipped: Vec<String>,
    /// Part of the text could not be read as typed, and why.
    unread: Option<(Confidence, String)>,
}
impl Head {
    fn numbered(&self) -> bool {
        self.num > 0 || !self.lot.is_empty()
    }
}

/// How one part of the query compares with the answer.
#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum M {
    Exact,
    Alias,
    Corrected,
    InRange,
    Inferred,
    NotFound,
    Conflict,
}
#[derive(Serialize, Clone, Default, Debug)]
pub struct Match {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street_type: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suburb: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<M>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postcode: Option<M>,
    /// North, south and so on, after the street type.
    #[serde(skip)]
    pub dir: Option<M>,
    /// Differences between the query and the answer that no field above shows, and the best confidence they allow.
    #[serde(skip)]
    pub why: Vec<String>,
    #[serde(skip)]
    pub cap: Option<Confidence>,
}
impl Match {
    /// Every difference goes through here, so none can be left out of the notes or the confidence.
    fn differs(&mut self, cap: Confidence, why: String) {
        self.why.push(why);
        if self.cap.is_none_or(|c| c < cap) {
            self.cap = Some(cap);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    Addr(u32),
    Building(u32),
    Street(u32),
    Loc(u32),
    Pc(u16),
}
#[derive(Clone, Debug)]
struct Cand {
    at: At,
    street: u32,
    pen: f32,
    m: Match,
    extra: Vec<String>,
}

#[derive(Serialize, Clone, Default, Debug)]
pub struct Parts {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub building: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub level: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lot: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub street: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suburb: String,
    pub state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub postcode: String,
}
#[derive(Serialize, Clone, Copy, Debug)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}
#[derive(Serialize, Clone, Copy, PartialEq, PartialOrd, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Exact,
    High,
    Medium,
    Low,
}
impl Confidence {
    pub fn worst(self, o: Self) -> Self {
        if self > o { self } else { o }
    }
}
#[derive(Serialize, Clone, Debug)]
pub struct Place {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub address: String,
    pub location: LatLon,
    pub accuracy: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub matched: Option<Match>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    pub parts: Parts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parcel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_address_id: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
    /// For a retired address: the address it became.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<Box<Place>>,
    /// Set when the search named an earlier version of this address. It is the id of that version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub former_id: Option<String>,
    /// For landmarks and businesses, which come from OpenStreetMap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Its own street address, and whose data says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub street_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_source: Option<String>,
    /// Whose data has the place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearest_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub osm_id: Option<String>,
}
#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Ambiguous,
    NotFound,
}
#[derive(Serialize, Clone, Debug)]
pub struct Answer {
    pub status: Status,
    pub results: Vec<Place>,
}

const RETIRED: &str = "Retired: no data supplier lists this address any more";
const UNIT_WORDS: &[&str] = &[
    "UNIT",
    "U",
    "FLAT",
    "F",
    "APARTMENT",
    "APT",
    "SUITE",
    "STE",
    "SHOP",
    "OFFICE",
    "ROOM",
    "RM",
    "VILLA",
    "TOWNHOUSE",
    "FACTORY",
    "FCTY",
    "WAREHOUSE",
    "STUDIO",
    "SHED",
    "KIOSK",
    "TENANCY",
    "PENTHOUSE",
    "BLOCK",
    "SITE",
    "DUPLEX",
    "COTTAGE",
    "BUNGALOW",
];
const METRO: &[(&str, &str)] = &[
    ("Sydney", "NSW"),
    ("Melbourne", "VIC"),
    ("Brisbane City", "QLD"),
    ("Perth", "WA"),
    ("Adelaide", "SA"),
    ("Hobart", "TAS"),
    ("Darwin City", "NT"),
    ("City", "ACT"),
    ("Newcastle", "NSW"),
    ("Wollongong", "NSW"),
    ("Geelong", "VIC"),
];
const LEVEL_WORDS: &[&str] = &["LEVEL", "LVL", "LEV", "L", "FLOOR", "FL"];
const WHERE_WORDS: &[&str] = &["REAR", "FRONT", "GROUND", "BASEMENT", "MEZZANINE", "UPPER", "LOWER", "GF"];

fn digits(s: &str) -> u32 {
    s.bytes().take_while(u8::is_ascii_digit).fold(0u32, |a, b| a.saturating_mul(10).saturating_add((b - b'0') as u32))
}
/// "15" or "15A" as (15, "A"). Ordinals like 5TH are street names, not numbers.
fn number(s: &str) -> Option<(u32, String)> {
    let k = s.bytes().take_while(u8::is_ascii_digit).count();
    let t = &s[k..];
    if k == 0 || k > 6 || t.len() > 2 || matches!(t, "ST" | "ND" | "RD" | "TH") || !t.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((digits(s), t.into())).filter(|x| x.0 > 0)
}
fn joined<'a>(t: &'a str, words: &[&str]) -> Option<&'a str> {
    let k = t.bytes().position(|b| b.is_ascii_digit())?;
    (k > 0 && words.contains(&&t[..k]) && number(&t[k..]).is_some()).then(|| &t[k..])
}
fn postal(t: &[String]) -> usize {
    const F: &[&str] = &[
        "P O BOX",
        "P / O BOX",
        "PO BOX",
        "POBOX",
        "POST OFFICE BOX",
        "G P O BOX",
        "GPO BOX",
        "GPOBOX",
        "LOCKED BAG",
        "LOCKED MAIL BAG",
        "LMB",
        "PRIVATE BAG",
        "PRIVATE MAIL BAG",
        "PMB",
    ];
    for f in F {
        let k = f.split(' ').count();
        if t.len() >= k && t[..k].join(" ") == *f {
            return k + (t.get(k).is_some_and(|x| x.as_bytes()[0].is_ascii_digit())) as usize;
        }
    }
    0
}
fn corner_word(w: &String) -> bool {
    matches!(w.as_str(), "THE" | "CNR" | "CRN" | "CORNER" | "OF" | "INTERSECTION" | "JUNCTION" | "BETWEEN")
}
fn opens(t: &[String], i: usize) -> bool {
    t.get(i).is_some_and(|w| {
        w == "LOT"
            || number(w).is_some()
            || UNIT_WORDS.contains(&w.as_str())
            || LEVEL_WORDS.contains(&w.as_str())
            || WHERE_WORDS.contains(&w.as_str())
            || joined(w, UNIT_WORDS).is_some()
            || joined(w, LEVEL_WORDS).is_some()
    })
}

/// Reads unit, level, lot and street number from t[i..]; returns where the street starts.
fn head(t: &[String], mut i: usize) -> (Head, usize) {
    let mut h = Head::default();
    let k = postal(&t[i..]);
    if k > 0 {
        h.po_box = true;
        return (h, i + k);
    }
    let has_num = |x: Option<&String>| x.is_some_and(|w| number(w).is_some());
    while i < t.len() {
        let w = t[i].as_str();
        let nx = t.get(i + 1);
        if w == "," {
            i += 1;
            continue;
        }
        if h.num > 0 {
            break;
        }
        if w == "LOT"
            && nx.is_some_and(|x| {
                x.bytes().any(|b| b.is_ascii_digit())
                    || t.len() > i + 2 && (x == "CP" || x.len() == 1 && x.as_bytes()[0].is_ascii_alphabetic())
            })
        {
            h.lot = nx.unwrap().clone();
            i += 2;
            continue;
        }
        if LEVEL_WORDS.contains(&w) && has_num(nx) {
            h.level = digits(nx.unwrap());
            i += 2;
            if t.get(i).is_some_and(|x| x == "/") {
                i += 1;
            }
            continue;
        }
        if let Some(d) = joined(w, LEVEL_WORDS) {
            h.level = digits(d);
            i += 1;
            if t.get(i).is_some_and(|x| x == "/") {
                i += 1;
            }
            continue;
        }
        if w.as_bytes()[0].is_ascii_digit() && nx.is_some_and(|x| x == "FLOOR" || x == "LEVEL") && number(w).is_none() {
            h.level = digits(w);
            i += 2;
            continue;
        }
        if UNIT_WORDS.contains(&w)
            && nx.is_some_and(|x| {
                x.len() <= 5
                    && (x.bytes().any(|b| b.is_ascii_digit()) && !(number(x).is_none() && x.ends_with("TH"))
                        || x.len() == 1 && x.as_bytes()[0].is_ascii_alphabetic())
            })
            && t.len() > i + 2
        {
            h.unit = nx.unwrap().clone();
            i += 2;
            if t.get(i).is_some_and(|x| x == "/" || x == "-") {
                i += 1;
            }
            continue;
        }
        if let Some(d) = joined(w, UNIT_WORDS) {
            h.unit = d.into();
            i += 1;
            if t.get(i).is_some_and(|x| x == "/" || x == "-") {
                i += 1;
            }
            continue;
        }
        if WHERE_WORDS.contains(&w) {
            let k = i + 1 + nx.is_some_and(|x| x == "FLOOR" || x == "OF") as usize;
            if opens(t, k) || t.get(k).is_some_and(|x| x == "," || x == "/") && opens(t, k + 1) {
                h.spot.push(if w == "GF" { "GROUND".into() } else { w.into() });
                i = k;
                continue;
            }
        }
        // "G12/36 Collins St": a unit with a letter prefix.
        if nx.is_some_and(|x| x == "/") && has_num(t.get(i + 2)) && w.len() <= 5 && (w.len() == 1 || w.bytes().any(|b| b.is_ascii_digit()))
        {
            if !h.unit.is_empty() && h.level == 0 {
                h.level = digits(&h.unit);
            }
            h.unit = w.into();
            i += 2;
            continue;
        }
        let Some((n, s)) = number(w) else { break };
        // "36 1/2 Collins St"
        if t.len() > i + 4 && t[i + 1] == "1" && t[i + 2] == "/" && t[i + 3] == "2" && number(&t[i + 4]).is_none() {
            (h.num, h.sfx, h.half) = (n, s, true);
            i += 4;
            break;
        }
        // "3 15 Smith St" is unit 3 at 15.
        if has_num(nx) && h.unit.is_empty() && t.len() > i + 2 {
            h.unit = w.into();
            i += 1;
            continue;
        }
        h.num = n;
        h.sfx = s;
        i += 1;
        if t.get(i).is_some_and(|x| x == "-") && has_num(t.get(i + 1)) {
            (h.last, h.last_sfx) = number(&t[i + 1]).unwrap_or_default();
            i += 2;
        } else if h.sfx.is_empty()
            && t.len() > i + 2
            && t[i].len() == 1
            && matches!(t[i].as_str(), "A" | "B" | "C" | "D")
            && t[i + 1].len() > 2
        {
            h.sfx = t[i].clone();
            i += 1;
        }
    }
    (h, i)
}

struct Ext<'a>(Vec<&'a str>);
impl Ext<'_> {
    fn g(&self, i: usize) -> &str {
        self.0.get(i).copied().unwrap_or("")
    }
}

pub struct LocHyp {
    pub loc: u32,
    pub start: usize,
    pub pen: f32,
    pub m: M,
    pub extra: Vec<String>,
}
pub struct StHyp {
    pub text: String,
    pub typ: Option<u16>,
    pub sfx: Option<&'static str>,
    pub pen: f32,
    pub extra: Vec<String>,
}

impl Engine {
    pub fn new(d: Data) -> Self {
        let mut abbr = FxHashMap::default();
        for i in 0..d.type_abbr.len() {
            if let Some((a, t)) = d.type_abbr.get(i as u32).split_once('\t') {
                abbr.insert(a, t.parse().unwrap_or(0));
            }
        }
        let loc_letters = (0..d.loc_names.len() as u32).map(|i| letters(d.loc_names.get(i))).collect();
        let current = d.addrs.par_iter().filter(|a| !a.retired()).count();
        Self { d, abbr, loc_letters, current, places: None }
    }
    fn ext(&self, a: &Addr) -> Ext<'static> {
        if a.ext == 0 { Ext(vec![]) } else { Ext(self.d.ext.get(a.ext).split('\t').collect()) }
    }
    fn unit_text(&self, a: &Addr, e: &Ext) -> String {
        if a.flat == 0 { format!("{}{}", e.g(3), e.g(4)) } else { format!("{}{}{}", e.g(3), a.flat, e.g(4)) }
    }
    pub fn keys_named(&self, l: u32, n: u32) -> &'static [Key] {
        let k = self.d.loc_streets(l);
        let a = k.partition_point(|k| k.name < n);
        let b = a + k[a..].partition_point(|k| k.name == n);
        &k[a..b]
    }
    pub fn named(&self, n: u32) -> impl Iterator<Item = &'static Key> + use<> {
        let d = &self.d;
        let k = d.keys;
        d.by_name[d.name_at[n as usize] as usize..d.name_at[n as usize + 1] as usize].iter().map(move |i| &k[*i as usize])
    }
    pub fn in_postcode(&self, l: u32, pc: u16) -> bool {
        let p = self.d.pcs;
        let a = p.partition_point(|x| x.pc < pc);
        p[a..].iter().take_while(|x| x.pc == pc).any(|x| x.loc == l)
    }
    fn km(&self, a: u32, b: u32) -> f64 {
        let (a, b) = (&self.d.locs[a as usize], &self.d.locs[b as usize]);
        let y = (a.lat - b.lat) as f64;
        let x = (a.lon as f64 - b.lon as f64) * (a.lat as f64 / 1e7).to_radians().cos();
        (x * x + y * y).sqrt() * M_PER_UNIT / 1000.0
    }

    /// How well suburb l agrees with the state and postcode in the query.
    pub fn region(&self, l: u32, st: Option<u8>, pc: Option<u16>, m: &mut Match) -> f32 {
        let x = &self.d.locs[l as usize];
        let mut p = 0.0;
        let pc_ok = pc.map(|c| c == x.pc || self.in_postcode(l, c));
        if let Some(ok) = pc_ok {
            m.postcode = Some(if ok { M::Exact } else { M::Conflict });
            if !ok {
                p += if pc_state(pc.unwrap()).is_some_and(|s| s != x.state) { 28.0 } else { 14.0 };
            }
        }
        if let Some(s) = st {
            let ok = s == x.state;
            m.state = Some(if ok { M::Exact } else { M::Conflict });
            if !ok {
                p += if pc_ok == Some(true) { 14.0 } else { 34.0 };
            }
        }
        p
    }

    pub fn suburbs(&self, w: &[String]) -> Vec<LocHyp> {
        let d = &self.d;
        let n = w.len();
        let mut o: Vec<LocHyp> = vec![];
        let mut near = vec![];
        let find = |t: &str| -> &'static [LocKey] {
            let Some(i) = d.loc_names.find(t) else { return &[] };
            self.loc_keys(i)
        };
        for drop in 0..=2.min(n.saturating_sub(1)) {
            let end = n - drop;
            let rest = &w[end..];
            let dp = if drop == 0 {
                0.0
            } else if !find(&rest.join(" ")).is_empty() && rest != ["CENTRAL"] || rest == ["CBD"] || rest == ["CITY"] {
                4.0
            } else {
                9.0 * drop as f32
            };
            for len in 1..=5.min(end) {
                let t = w[end - len..end].join(" ");
                let mut add = |ks: &[LocKey], p: f32, m: Option<M>| {
                    for k in ks {
                        o.push(LocHyp {
                            loc: k.loc,
                            start: end - len,
                            pen: dp + p + [0.0, 1.0, 15.0][k.alias as usize],
                            m: m.unwrap_or(if k.alias > 0 { M::Alias } else { M::Exact }),
                            extra: rest.to_vec(),
                        });
                    }
                };
                add(find(&t), 0.0, None);
                if drop == 0 && t.len() >= 4 {
                    d.loc_typos.near(&t, &mut near);
                    for i in &near {
                        add(self.loc_keys(*i), if t.len() < 6 { 14.0 } else { 9.0 }, Some(M::Corrected));
                    }
                }
                // "North Fitzroy" is Fitzroy North, and "Melton West" could be typed "West Melton".
                if len == 2
                    && find(&t).is_empty()
                    && let Some(x) = direction(&w[end - 2])
                {
                    add(find(&format!("{} {x}", w[end - 1])), 0.5, Some(M::Alias));
                }
            }
        }
        if o.is_empty() || o.iter().all(|h| h.pen > 9.5) {
            for len in 1..=3.min(n) {
                let t = w[n - len..].join(" ");
                if t.len() < 7 {
                    continue;
                }
                let lt = letters(&t);
                for i in 0..d.loc_names.len() as u32 {
                    if (self.loc_letters[i as usize] ^ lt).count_ones() <= 4 && edits(t.as_bytes(), d.loc_names.get(i).as_bytes(), 2) == 2 {
                        for k in self.loc_keys(i) {
                            o.push(LocHyp { loc: k.loc, start: n - len, pen: 19.0, m: M::Corrected, extra: vec![] });
                        }
                    }
                }
            }
        }
        o
    }
    fn loc_keys(&self, name: u32) -> &'static [LocKey] {
        let k = self.d.loc_keys;
        let a = k.partition_point(|x| x.name < name);
        let b = a + k[a..].partition_point(|x| x.name == name);
        &k[a..b]
    }

    pub fn street_readings(&self, w: &[String]) -> Vec<StHyp> {
        let mut o: Vec<StHyp> = vec![];
        let n = w.len();
        if n == 0 {
            return o;
        }
        let mut add = |b: &[String], typ, sfx, pen: f32, extra: &[String]| {
            if !b.is_empty() {
                o.push(StHyp { text: b.join(" "), typ, sfx, pen, extra: extra.to_vec() });
                if b[0] == "THE" && b.len() > 1 {
                    o.push(StHyp { text: b[1..].join(" "), typ, sfx, pen: pen + 1.0, extra: extra.to_vec() });
                }
            }
        };
        let typ = |x: &String| self.abbr.get(x.as_str()).copied();
        let ends = |add: &mut dyn FnMut(&[String], Option<u16>, Option<&'static str>, f32, &[String]),
                    b: &[String],
                    s: Option<&'static str>,
                    p: f32,
                    ex: &[String]| {
            if b.len() > 1
                && let Some(t) = typ(&b[b.len() - 1])
            {
                add(&b[..b.len() - 1], Some(t), s, p, ex);
            }
            add(b, None, s, p, ex);
        };
        ends(&mut add, w, None, 0.0, &[]);
        if n > 1
            && let Some(s) = direction(&w[n - 1])
        {
            ends(&mut add, &w[..n - 1], Some(s), 0.0, &[]);
        }
        // "Smith St Somewhere": words after the street type that match nothing.
        for k in 1..n.saturating_sub(1) {
            if let Some(t) = typ(&w[k]) {
                add(&w[..k], Some(t), None, 8.0 * (n - k - 1).min(3) as f32, &w[k + 1..]);
            }
        }
        // "Esplanade" alone is a street with no type; "Boulevard" may be stored as "The Boulevard".
        if n == 1
            && let Some(t) = typ(&w[0])
        {
            let f = self.d.types.get(t as u32);
            add(&["THE".to_string(), f.to_string()], None, None, 1.0, &[]);
            if f != w[0] {
                add(&[f.to_string()], None, None, 0.0, &[]);
            }
        }
        o
    }

    /// The cost of answering a query that said typ/sfx with street key k.
    fn form(&self, k: &Key, h: &StHyp, m: &mut Match) -> f32 {
        let mut p = k.alias as f32;
        match h.typ {
            Some(t) if t == k.typ => m.street_type = Some(M::Exact),
            Some(_) => {
                m.street_type = Some(M::Conflict);
                p += if k.typ == 0 { 10.0 } else { 14.0 };
            }
            None if k.typ != 0 => {
                m.street_type = Some(M::Inferred);
                p += 3.0;
            }
            None => {}
        }
        let have = self.d.suffixes.get(k.suffix as u32);
        let (q, how) = match h.sfx {
            Some(s) if s == have => (0.0, Some(M::Exact)),
            Some(_) => (7.0, Some(M::Conflict)),
            None if have.is_empty() => (0.0, None),
            None => (5.0, Some(M::Inferred)),
        };
        m.dir = how;
        p + q
    }

    /// Finds the best house on a street. Returns None when the number is not there.
    fn house(&self, s: u32, h: &Head, pc: Option<u16>) -> Option<(At, f32, M, Option<M>)> {
        let a = self.d.houses(s);
        let base = self.d.streets[s as usize].first;
        if h.num == 0 {
            // A lot with no street number is the likelier one to be asked for by its lot.
            let fit =
                |x: &Addr| (x.num > 0) as u8 as f32 + 0.6 * x.retired() as u8 as f32 + 0.2 * (x.flags & (ALIAS | UNIT) > 0) as u8 as f32;
            return a
                .iter()
                .enumerate()
                .filter(|(_, x)| x.ext > 0 && self.ext(x).g(7) == h.lot)
                .min_by(|x, y| fit(x.1).total_cmp(&fit(y.1)))
                .map(|(i, x)| (At::Addr(base + i as u32), fit(x), M::Exact, None));
        }
        let score = |x: &Addr| -> (f32, Option<M>, bool) {
            let e = self.ext(x);
            let ns = e.g(1);
            let u = self.unit_text(x, &e);
            let mut p = if h.sfx == ns {
                0.0
            } else if h.sfx.is_empty() {
                1.5
            } else if ns.is_empty() {
                5.0
            } else {
                8.0
            };
            if h.last > 0 {
                p += if x.last != h.last {
                    0.5
                } else if e.g(2) != h.last_sfx {
                    0.3
                } else {
                    0.0
                };
            }
            let mut um = None;
            let mut building = false;
            if !h.unit.is_empty() {
                (um, p) = if u == h.unit {
                    (Some(M::Exact), p)
                } else if u.is_empty() {
                    (Some(M::NotFound), p + 6.0)
                } else {
                    building = true;
                    (Some(M::NotFound), p + 7.0)
                };
            } else if !u.is_empty() {
                p += 0.5;
                building = true;
            }
            if h.level == 0 && x.level > 0 && !h.unit.is_empty() {
                p += 0.1;
            }
            if h.level > 0 && x.level as u32 != h.level {
                p += if x.level == 0 { 0.5 } else { 3.0 };
            }
            if x.flags & ALIAS > 0 {
                p += 0.2;
            }
            // More than any tie-break above, so a current address at the same number wins.
            if x.retired() {
                p += 0.6;
            }
            if pc.is_some_and(|c| c != x.pc) {
                p += 0.3;
            }
            (p, um, building)
        };
        let lo = a.partition_point(|x| x.num < h.num);
        let mut best: Option<(At, f32, M, Option<M>)> = None;
        for (i, x) in a[lo..].iter().enumerate().take_while(|(_, x)| x.num == h.num) {
            let (p, um, b) = score(x);
            let id = base + (lo + i) as u32;
            if best.as_ref().is_none_or(|y| p < y.1) {
                best = Some((if b { At::Building(id) } else { At::Addr(id) }, p, M::Exact, um));
                if p == 0.0 {
                    break;
                }
            }
        }
        if best.is_some() {
            return best;
        }
        // 12 is part of 10-14; 11 more likely belongs to the other side of the road.
        for (i, x) in a[..lo].iter().enumerate().filter(|(_, x)| x.last >= h.num) {
            let (p, um, b) = score(x);
            let p = p + if (h.num - x.num).is_multiple_of(2) { 2.0 } else { 14.0 } + (x.last - x.num) as f32 * 0.01;
            if best.as_ref().is_none_or(|y| p < y.1) {
                best = Some((if b { At::Building(base + i as u32) } else { At::Addr(base + i as u32) }, p, M::InRange, um));
            }
        }
        if best.is_none() && h.last > 0 && h.unit.is_empty() {
            // "3-15 Smith St" can mean unit 3 at 15
            return self
                .house(
                    s,
                    &Head { unit: h.num.to_string(), num: h.last, sfx: h.last_sfx.clone(), last: 0, last_sfx: String::new(), ..h.clone() },
                    pc,
                )
                .map(|b| (b.0, b.1 + 4.0, b.2, b.3))
                .filter(|b| b.3 == Some(M::Exact));
        }
        best
    }

    /// Records what was asked for and is not so at house `i`. `house` picks the closest fit, not always a true one.
    fn differences(&self, i: u32, h: &Head, how: M, m: &mut Match) {
        use Confidence::*;
        let x = &self.d.addrs[i as usize];
        let e = self.ext(x);
        if h.num == 0 {
            // Lots are numbered within a plan, so one street can have several with the same number.
            let mut v: Vec<(u32, u32)> = vec![];
            for y in self.d.houses(self.d.street_of(i)) {
                if !y.retired() && y.ext > 0 && !v.contains(&(y.num, y.last)) && self.ext(y).g(7) == h.lot {
                    v.push((y.num, y.last));
                }
            }
            if v.len() > 1 {
                m.differs(Medium, format!("{} addresses on this street are lot {}", v.len(), h.lot));
            } else if x.num > 0 {
                m.differs(High, format!("Lot {} is number {}{}", h.lot, x.num, e.g(1)));
            }
            return;
        }
        let asked = if h.last > 0 { format!("{}{}-{}{}", h.num, h.sfx, h.last, h.last_sfx) } else { format!("{}{}", h.num, h.sfx) };
        let mut have = format!("{}{}", x.num, e.g(1));
        if x.last > 0 {
            have.push_str(&format!("-{}{}", x.last, e.g(2)));
        }
        if how == M::InRange {
            if !(h.num - x.num).is_multiple_of(2) {
                m.differs(Medium, format!("{} may be on the other side of the street", h.num));
            }
            if !h.sfx.is_empty() || h.last > x.last {
                m.differs(Medium, format!("Number {asked} was not found"));
            }
        } else if x.num != h.num {
            // "3-15 Smith St", read as unit 3 at 15
            m.differs(High, format!("Read as unit {} at {have}", h.num));
        } else if h.sfx != e.g(1) {
            m.number = Some(M::Conflict);
            m.differs(Medium, format!("Number {asked} was not found; the closest is {have}"));
        } else if h.last > 0 && (h.last != x.last || h.last_sfx != e.g(2)) {
            m.number = Some(M::Conflict);
            let near = h.last.abs_diff(x.last.max(x.num)) <= 10;
            m.differs(if near { High } else { Medium }, format!("Number {asked} was not found; the closest is {have}"));
        }
        if h.half {
            m.number = Some(M::Conflict);
            m.differs(Medium, format!("Number {} 1/2 was not found; the closest is {have}", h.num));
        }
        if h.level > 0 && x.level as u32 != h.level {
            m.differs(High, format!("Level {} was not found", h.level));
        }
        if !h.lot.is_empty() && e.g(7) != h.lot {
            m.differs(High, format!("Lot {} was not found", h.lot));
        }
        let floor = self.d.ltypes.get(x.ltype as u32);
        for w in h.spot.iter().filter(|w| !floor.contains(w.as_str())) {
            m.differs(High, format!("Ignored: {}", title(w)));
        }
    }

    fn read(&self, w: &[String], h: &Head, st: Option<u8>, pc: Option<u16>, base: f32, out: &mut Vec<Cand>) {
        let d = &self.d;
        if w.is_empty() {
            if h.po_box
                && let Some(c) = pc
            {
                for (i, p) in self.in_pc(c).iter().take(5).enumerate() {
                    out.push(Cand {
                        at: At::Loc(p.loc),
                        street: 0,
                        pen: base + 2.0 + i as f32 * 5.0,
                        m: Match { postcode: Some(M::Exact), ..Default::default() },
                        extra: vec![],
                    });
                }
                return;
            }
            if let Some(c) = pc
                && d.pcs.binary_search_by_key(&c, |p| p.pc).is_ok()
            {
                out.push(Cand {
                    at: At::Pc(c),
                    street: 0,
                    pen: base + if h.numbered() { 45.0 } else { 0.0 },
                    m: Match { postcode: Some(M::Exact), number: h.numbered().then_some(M::NotFound), ..Default::default() },
                    extra: vec![],
                });
            }
            return;
        }
        let mut near = vec![];
        let mut found: Vec<(Key, f32, Match, Vec<String>)> = vec![];
        let subs = self.suburbs(w);
        for l in &subs {
            let mut m = Match { suburb: Some(l.m), ..Default::default() };
            let lp = base + l.pen + self.region(l.loc, st, pc, &mut m);
            // The suburb alone answers a suburb query, and is the fallback for a street it does not have.
            let mut sm = m.clone();
            if l.start > 0 {
                sm.street = Some(M::NotFound);
            }
            if h.numbered() {
                sm.number = Some(M::NotFound);
            }
            out.push(Cand {
                at: At::Loc(l.loc),
                street: 0,
                pen: lp
                    + if h.po_box {
                        1.0
                    } else if l.start > 0 {
                        44.0 + l.start as f32
                    } else if h.numbered() {
                        37.0
                    } else if l.extra.is_empty() {
                        0.0
                    } else {
                        10.0
                    },
                m: sm,
                extra: if l.start > 0 { w[..l.start].to_vec() } else { l.extra.clone() },
            });
            if l.start == 0 || lp > 60.0 {
                continue;
            }
            let hyps = self.street_readings(&w[..l.start]);
            let mut hit = false;
            for r in &hyps {
                let mut go = |id: u32, p: f32, how: M| {
                    for k in self.keys_named(l.loc, id) {
                        let mut m = m.clone();
                        m.street = Some(if k.alias == 1 && how == M::Exact { M::Alias } else { how });
                        let f = self.form(k, r, &mut m);
                        hit = true;
                        found.push((*k, lp + r.pen + p + f, m, [&r.extra[..], &l.extra[..]].concat()));
                    }
                };
                if let Some(i) = d.names.find(&r.text) {
                    go(i, 0.0, M::Exact);
                }
                if r.text.len() >= 3 {
                    d.name_typos.near(&r.text, &mut near);
                    for i in &near {
                        go(*i, if r.text.len() < 5 { 15.0 } else { 9.0 }, M::Corrected);
                    }
                }
                if let Some(i) = ordinal(&r.text).and_then(|o| d.names.find(o)) {
                    go(i, 9.0, M::Corrected);
                }
            }
            if !hit && lp < 30.0 {
                // Two mistakes, or a name typed in part: check this suburb's own streets.
                for r in &hyps {
                    for k in d.loc_streets(l.loc) {
                        let nm = d.names.get(k.name);
                        let p = if r.text.len() >= 6 && edits(r.text.as_bytes(), nm.as_bytes(), 2) == 2 {
                            19.0
                        } else if r.text.len() >= 4 && part_of(&r.text, nm) {
                            13.0
                        } else if nm.len() >= 4 && part_of(nm, &r.text) {
                            17.0
                        } else {
                            continue;
                        };
                        let mut m = m.clone();
                        m.street = Some(M::Corrected);
                        let f = self.form(k, r, &mut m);
                        found.push((*k, lp + r.pen + p + f, m, r.extra.clone()));
                    }
                }
            }
        }
        let best = found.iter().map(|f| f.1).fold(99.0, f32::min);
        let numbered_ok = !h.numbered() || found.iter().any(|f| f.1 < 24.0 && self.house(f.0.street, h, pc).is_some());
        let far_off = best > 24.0 || !numbered_ok;
        if far_off || best > 8.0 && pc.is_some() {
            // Never answer in another suburb with no more reason than a street name when a suburb was given.
            let is_suburb = subs.iter().any(|l| l.start == 0 && l.pen < 2.0 && l.extra.is_empty());
            let named_place = subs.iter().any(|l| {
                l.start > 0 && l.pen < 2.0 && l.extra.is_empty() && self.street_readings(&w[..l.start]).iter().any(|r| r.typ.is_some())
            });
            // The suburb may be missing, wrong or a neighbour: look for the street by name.
            let mut wide = |r: &StHyp, id: u32, p: f32, how: M, from: Option<(&LocHyp, f32)>| {
                for k in self.named(id) {
                    let mut m = Match::default();
                    let x = &d.locs[k.loc as usize];
                    let q = match from {
                        Some((l, lp)) => {
                            let y = &d.locs[l.loc as usize];
                            if k.loc == l.loc || x.state != y.state {
                                continue;
                            }
                            let km = self.km(k.loc, l.loc);
                            // "Sydney" often means all of it; "Newtown" means Newtown or next door.
                            let (reach, per) = if METRO.contains(&(d.loc_disp.get(y.first), STATES[y.state as usize])) {
                                (45.0, 0.2)
                            } else {
                                (15.0, 0.6)
                            };
                            if km > reach {
                                continue;
                            }
                            let km = km * per;
                            let lp = lp + self.region(k.loc, st, pc, &mut m) * 0.8;
                            m.suburb = Some(M::Conflict);
                            lp + 13.0 + km as f32
                        }
                        None => {
                            if named_place {
                                continue;
                            }
                            let rp = self.region(k.loc, st, pc, &mut m);
                            if rp > 0.0 {
                                continue;
                            }
                            m.suburb = Some(M::Inferred);
                            // "139 Carlton VIC" names a suburb, so a Carlton Road somewhere else is a weak guess.
                            let loose = r.typ.is_none() && k.typ != 0 && pc.is_none();
                            (if pc.is_some() { 3.0 } else { 6.0 })
                                + if loose { 5.0 } else { 0.0 }
                                + if loose && is_suburb { 6.0 } else { 0.0 }
                        }
                    };
                    m.street = Some(if k.alias == 1 && how == M::Exact { M::Alias } else { how });
                    let f = self.form(k, r, &mut m);
                    found.push((*k, base + r.pen + p + q + f, m, r.extra.clone()));
                }
            };
            let mut seen: Vec<(u32, usize)> = vec![];
            for l in subs.iter().filter(|l| far_off && l.start > 0 && l.pen < 12.0) {
                if seen.contains(&(l.loc, l.start)) {
                    continue;
                }
                seen.push((l.loc, l.start));
                let lp = l.pen + self.region(l.loc, st, pc, &mut Match::default());
                if lp > 16.0 {
                    continue;
                }
                for r in &self.street_readings(&w[..l.start]) {
                    if r.pen > 0.0 {
                        continue;
                    }
                    // The suburb does have this street, just not the number: a nearby one is a weaker guess.
                    let has = d.names.find(&r.text).is_some_and(|i| !self.keys_named(l.loc, i).is_empty()) as u32 as f32 * 10.0;
                    if let Some(i) = d.names.find(&r.text) {
                        wide(r, i, has, M::Exact, Some((l, lp)));
                    }
                    if r.text.len() >= 5 {
                        d.name_typos.near(&r.text, &mut near);
                        for i in &near {
                            wide(r, *i, 9.0, M::Corrected, Some((l, lp)));
                        }
                    }
                }
            }
            let hy = self.street_readings(w);
            let mut any = false;
            for r in &hy {
                if let Some(i) = d.names.find(&r.text) {
                    any = true;
                    wide(r, i, 0.0, M::Exact, None);
                }
            }
            if !any && far_off {
                for r in &hy {
                    if r.text.len() >= 5 {
                        d.name_typos.near(&r.text, &mut near);
                        for i in &near {
                            wide(r, *i, 9.0, M::Corrected, None);
                        }
                    }
                }
            }
        }
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (k, p, mut m, extra) in found.into_iter().take(3000) {
            let c = if !h.numbered() {
                {
                    // "Jerrara Falls" is the falls, not Jerrara Falls Trail, unless someone says trail.
                    let none = match (d.houses(k.street).is_empty(), m.street_type) {
                        (false, _) => 0.0,
                        (_, None | Some(M::Exact)) => 1.0,
                        _ => 9.0,
                    };
                    Cand { at: At::Street(k.street), street: k.street, pen: p + none + if h.po_box { 40.0 } else { 0.0 }, m, extra }
                }
            } else if let Some((at, hp, nm, um)) = self.house(k.street, h, pc) {
                m.number = Some(nm);
                m.unit = um;
                if let At::Addr(i) | At::Building(i) = at {
                    self.differences(i, h, nm, &mut m);
                }
                Cand { at, street: k.street, pen: p + hp, m, extra }
            } else {
                m.number = Some(M::NotFound);
                if !h.unit.is_empty() {
                    m.unit = Some(M::NotFound);
                }
                Cand { at: At::Street(k.street), street: k.street, pen: p + 32.0, m, extra }
            };
            out.push(c);
        }
    }

    /// Finds an address, street, suburb or postcode, or failing those a landmark or business.
    pub fn search(&self, q: &str, limit: usize) -> Answer {
        let (mut a, mut pen) = self.addresses(q, limit);
        if let Some(p) = self.better_than_suburb(q, &a) {
            a.results.insert(0, p);
            a.results.truncate(limit);
            a.status = Status::Ok;
            return a;
        }
        // "Westfield Doncaster" could be Westfield Drive, but nobody said Drive.
        if a.results
            .first()
            .is_some_and(|p| p.kind == "street" && p.matched.as_ref().is_some_and(|m| matches!(m.street_type, None | Some(M::Inferred))))
        {
            pen += 5.0;
        }
        // "KFC near 619 Doncaster Rd": the address says where to look, and is not the answer.
        let t = tokens(q, true);
        if self.places.is_some()
            && !head(&t, 0).0.numbered()
            && let Some(c) = crate::context::cues(&t).into_iter().find(|c| c.strong)
        {
            if let Some(x) = self.landmarks(q, limit, 20.0) {
                return x;
            }
            let mut x = self.search(&t[c.from..].join(" "), limit);
            if !x.results.is_empty() {
                // As it was typed.
                let what = crate::context::what(&t[..c.end]);
                let said = |x: &&str| tokens(x, false).iter().all(|y| what.contains(y));
                let w: Vec<&str> = q.split_whitespace().filter(said).take(what.len()).collect();
                let w = w.join(" ");
                if x.status == Status::Ok {
                    x.results.truncate(1);
                }
                for p in &mut x.results {
                    p.confidence = Some(Confidence::Low);
                    p.notes.push(format!("No match for {w} near this location. The reference location is returned"));
                }
                return x;
            }
        }
        // Text that starts with a house number is an address if any street fits it, unlike "7 eleven richmond".
        let numbered = || head(&tokens(q, true), 0).0.numbered();
        if pen <= 1.9 || self.places.is_none() || (pen <= 24.0 || a.results.first().is_some_and(|p| p.kind == "street")) && numbered() {
            return a;
        }
        // Text that reads as a suburb and nothing else is one, unless a landmark has just that name.
        if a.results.first().is_some_and(|p| {
            p.kind == "suburb"
                && p.matched.as_ref().is_some_and(|m| m.street.is_none())
                && !p.notes.iter().any(|n| n.starts_with("Ignored"))
        }) {
            pen = pen.min(6.0);
        }
        let Some(mut x) = self.landmarks(q, limit, pen) else { return a };
        // "12 A'Beckett St" is a house, and "Building 12" is not it. "7 Eleven, Smith St" is a shop.
        let h = head(&t, 0).0;
        if h.num > 0 && t.iter().any(|w| self.abbr.contains_key(w.as_str())) {
            let n = h.num.to_string();
            x.results.retain(|p| p.name.as_ref().is_some_and(|s| tokens(s, false).first().is_some_and(|w| w.starts_with(&n))));
            if x.results.is_empty() {
                return a;
            }
        }
        x
    }
    /// The answer, and the penalty of the best result: 0 is a perfect fit.
    pub fn addresses(&self, q: &str, limit: usize) -> (Answer, f32) {
        let q = plain(q);
        let mut t = tokens(&q, true);
        t.truncate(40);
        // "36COLLINS ST"
        for i in 0..t.len() {
            let k = t[i].bytes().take_while(u8::is_ascii_digit).count();
            if (1..=5).contains(&k)
                && t[i].len() > k + 2
                && t[i].len() < 30
                && t.len() > 1
                && t[i][k..].bytes().all(|b| b.is_ascii_uppercase())
            {
                let w = t[i].split_off(k);
                t.insert(i + 1, w);
                break;
            }
        }
        let unread = misread(&q);
        while t.last().is_some_and(|x| x.len() == 1 && !x.as_bytes()[0].is_ascii_alphanumeric()) {
            t.pop();
        }
        if t.is_empty() {
            return (Answer { status: Status::NotFound, results: vec![] }, 99.0);
        }
        if t.len() == 1
            && let Some(a) = self.by_id(&t[0]).or_else(|| self.by_id(&q.trim().to_ascii_uppercase()))
        {
            let p = self.address(a);
            let k = if p.retired { Confidence::Medium } else { Confidence::Exact };
            return (Answer { status: Status::Ok, results: vec![Place { confidence: Some(k), ..p }] }, 0.0);
        }
        let mut x = self.corners(&t, false);
        if !x.is_empty() {
            let status = if x.len() > 1 { Status::Ambiguous } else { Status::Ok };
            if x.len() > 1 {
                x.iter_mut().for_each(|p| p.confidence = Some(Confidence::Low));
            }
            x.truncate(limit);
            return (Answer { status, results: x }, 0.0);
        }
        let mut c: Vec<Cand> = vec![];
        let mut hd = Head::default();
        let lone_pc = t.len() == 1 && t[0].len() == 4 && digits(&t[0]) >= 200 && t[0].bytes().all(|b| b.is_ascii_digit());
        let run = |from: usize, base: f32, c: &mut Vec<Cand>| -> Head {
            let (h, i) = if lone_pc { (Head::default(), 0) } else { head(&t, from) };
            let w: Vec<String> = t[i..].iter().filter(|x| !matches!(x.as_str(), "," | "/" | "-")).cloned().collect();
            let mut h = h;
            h.unread.clone_from(&unread);
            h.skipped = t[..from].iter().filter(|x| !matches!(x.as_str(), "," | "/" | "-")).cloned().collect();
            for (w, st, pc) in tails(w, h.numbered()) {
                h.pc = h.pc.or(pc);
                self.read(&w, &h, st, pc, base, c);
            }
            h
        };
        let h0 = run(0, 0.0, &mut c);
        let best = |c: &[Cand]| c.iter().map(|x| x.pen).fold(99.0, f32::min);
        // "Rialto, 525 Collins St": skip a building or business name before the number.
        if !h0.numbered()
            && best(&c) > 9.0
            && let Some(k) = (1..t.len()).find(|k| opens(&t, *k) && head(&t, *k).0.numbered())
        {
            let mut c2 = vec![];
            let h2 = run(k, 2.0, &mut c2);
            if best(&c2) < best(&c) {
                c = c2;
                hd = h2;
            } else {
                hd = h0;
            }
        } else {
            hd.clone_from(&h0);
        }
        self.answer(c, &hd, limit)
    }

    fn answer(&self, mut c: Vec<Cand>, h: &Head, limit: usize) -> (Answer, f32) {
        let d = &self.d;
        c.retain(|x| x.pen < 75.0);
        let size = |x: &Cand| match x.at {
            At::Loc(l) => d.locs[l as usize].count,
            At::Pc(_) => 0,
            _ => {
                let l = d.streets[x.street as usize].loc;
                d.locs[l as usize].count
            }
        };
        c.sort_by(|a, b| a.pen.total_cmp(&b.pen).then_with(|| size(b).cmp(&size(a))));
        // "12 King St Perth" is in Tasmania, because the King St in the big Perth has no 12.
        if let Some(f) = c.first()
            && matches!(f.at, At::Addr(_) | At::Building(_))
            && f.m.state.is_none()
            && f.m.postcode.is_none()
            && f.m.suburb == Some(M::Exact)
        {
            let loc = |x: &Cand| &d.locs[d.streets[x.street as usize].loc as usize];
            let bigger = c.iter().find(|y| {
                matches!(y.at, At::Street(_))
                    && y.m.number == Some(M::NotFound)
                    && matches!(y.m.street, Some(M::Exact | M::Alias))
                    && y.m.suburb == Some(M::Exact)
                    && y.m.street_type != Some(M::Conflict)
                    && loc(y).name == loc(f).name
                    && size(y) > 3 * size(f)
            });
            if let Some(y) = bigger {
                let why = format!("{} has no number {}", self.street(y.street).address, h.num);
                c[0].m.differs(Confidence::Medium, why);
            }
        }
        let mut seen: Vec<At> = vec![];
        let mut o: Vec<Cand> = vec![];
        let floor = c.first().map_or(0.0, |x| x.pen);
        for x in c {
            if o.len() >= limit.max(6) || x.pen > floor + 25.0 {
                break;
            }
            if !seen.contains(&x.at) {
                seen.push(x.at);
                o.push(x);
            }
        }
        let Some(first) = o.first() else { return (Answer { status: Status::NotFound, results: vec![] }, 99.0) };
        let pos = |x: &Cand| {
            let p = self.place(x, h);
            p.location
        };
        let a = pos(first);
        let far = |b: LatLon| ((a.lat - b.lat).powi(2) + (a.lon - b.lon).powi(2)).sqrt();
        let street = |x: &Cand| matches!(x.at, At::Addr(_) | At::Building(_) | At::Street(_)).then_some(x.street);
        let far = |x: &Cand| far(pos(x)) > if street(x) != street(first) { 0.0004 } else { 0.003 };
        let rival = o[1..].iter().find(|x| x.pen < first.pen + 4.0 && far(x));
        // One Melbourne is far larger than the rest; two Richmonds are not.
        let ambiguous = rival.is_some_and(|r| !(matches!((first.at, r.at), (At::Loc(_), At::Loc(_))) && size(first) > 20 * size(r)));
        let mut results: Vec<Place> = o
            .iter()
            .take(limit)
            .map(|x| {
                let mut p = self.place(x, h);
                let missing = [x.m.number, x.m.street].contains(&Some(M::NotFound));
                let mut k = if missing || x.pen > 30.0 {
                    Confidence::Low
                } else if x.pen > 13.5 {
                    Confidence::Medium
                } else if x.pen > 1.6 || rival.is_some() {
                    Confidence::High
                } else {
                    Confidence::Exact
                };
                if ambiguous && x.pen < first.pen + 4.0 {
                    k = Confidence::Low;
                }
                if p.retired && matches!(k, Confidence::Exact | Confidence::High) {
                    k = Confidence::Medium;
                }
                if p.former_id.is_some() && k == Confidence::Exact {
                    k = Confidence::High;
                }
                let mut c = x.m.cap.unwrap_or(Confidence::Exact);
                if !x.extra.is_empty() {
                    c = if self.elsewhere(x) { Confidence::Medium } else { c.worst(Confidence::High) };
                }
                if let Some((u, _)) = &h.unread {
                    c = c.worst(*u);
                }
                if h.numbered() && self.unused(&p, h).is_some() {
                    c = c.worst(Confidence::High);
                }
                if !h.numbered() && (!h.unit.is_empty() || h.level > 0) || x.m.dir == Some(M::Conflict) {
                    c = c.worst(Confidence::Medium);
                }
                p.confidence = Some(k.worst(c));
                p
            })
            .collect();
        // An old version and the current one can both match.
        let mut ids = vec![];
        results.retain(|p| {
            let new = p.id.is_none() || !ids.contains(&p.id);
            ids.push(p.id.clone());
            new
        });
        (Answer { status: if ambiguous { Status::Ambiguous } else { Status::Ok }, results }, first.pen)
    }

    /// Whether the ignored words name a suburb nowhere near the answer, as in "36 Collins St Melbourne Perth".
    fn elsewhere(&self, x: &Cand) -> bool {
        let d = &self.d;
        let at = match x.at {
            At::Loc(l) => l,
            At::Pc(_) => return false,
            _ => d.streets[x.street as usize].loc,
        };
        let k = d.loc_names.find(&x.extra.join(" ")).map_or(&[][..], |i| self.loc_keys(i));
        !k.is_empty() && k.iter().all(|k| self.km(k.loc, at) > 60.0)
    }
    /// The words before the number, unless they are the building's name.
    fn unused(&self, p: &Place, h: &Head) -> Option<String> {
        let b = norm(&p.parts.building);
        let w = h.skipped.join(" ");
        (!w.is_empty() && !(b.contains(&w) || !b.is_empty() && w.contains(&b))).then_some(w)
    }

    fn place(&self, c: &Cand, h: &Head) -> Place {
        let d = &self.d;
        let mut notes = vec![];
        let mut c = c.clone();
        let c = &mut c;
        let mut p = match c.at {
            At::Addr(a) => self.address(a),
            At::Building(a) => {
                // the building, not whichever unit happens to be first
                let mut p = self.address(a);
                let x = &d.addrs[a as usize];
                let n = d
                    .houses(c.street)
                    .iter()
                    .filter(|y| y.num == x.num && y.last == x.last && y.flat > 0 && y.retired() == x.retired())
                    .count();
                p.id = None;
                p.parcel = None;
                p.main_address_id = None;
                p.parts.unit.clear();
                p.parts.level.clear();
                p.parts.building.clear();
                p.address = self.line(&p.parts);
                notes.push(format!(
                    "{n} units share this address{}",
                    if h.unit.is_empty() { "; add a unit number for a specific one" } else { "" }
                ));
                p
            }
            At::Street(s) => self.street(s),
            At::Loc(l) => self.suburb(l),
            At::Pc(pc) => self.postcode(pc).unwrap(),
        };
        if let Some(q) = h.pc
            && c.m.postcode == Some(M::Exact)
            && p.parts.postcode != format!("{q:04}")
        {
            if matches!(c.at, At::Loc(_)) {
                p.parts.postcode = format!("{q:04}");
                p.address = self.line(&p.parts);
            } else {
                c.m.postcode = Some(M::Corrected);
            }
        }
        let m = &c.m;
        let sub = p.parts.suburb.clone();
        if p.retired {
            notes.append(&mut p.notes);
        }
        if h.po_box {
            notes.push("PO boxes have no street location, so this is the area".into());
        }
        if m.number == Some(M::NotFound) && matches!(c.at, At::Street(_)) {
            let a = d.houses(c.street);
            let (lo, hi) = (a.iter().map(|x| x.num).find(|n| *n > 0), a.iter().map(|x| x.num.max(x.last)).max().unwrap_or(0));
            if h.num > 0 {
                notes.push(match lo {
                    Some(lo) => format!("No number {}{} on {}; known numbers run from {lo} to {hi}", h.num, h.sfx, p.address),
                    None => format!("No numbered addresses on {}", p.address),
                });
            } else {
                notes.push(format!("No lot {} on {}", h.lot, p.address));
            }
        }
        if m.number.is_none() && matches!(c.at, At::Street(_)) && d.houses(c.street).is_empty() {
            notes.push("No addresses are recorded on this street".into());
        }
        if m.number == Some(M::InRange) {
            notes.push(format!("{} is part of {}", h.num, p.parts.number));
        }
        if m.unit == Some(M::NotFound) && !matches!(c.at, At::Street(_)) {
            notes.push(format!("Unit {} was not found", h.unit));
        }
        if m.street == Some(M::NotFound) {
            notes.push(format!("Street not found in {sub}: {}", title(&c.extra.join(" "))));
        } else if !c.extra.is_empty() {
            notes.push(format!("Ignored: {}", title(&c.extra.join(" "))));
        }
        if m.street == Some(M::Corrected) {
            notes.push(format!("Street name corrected to {}", p.parts.street));
        }
        if m.street == Some(M::Alias) {
            notes.push(format!("Official street name is {}", p.parts.street));
        }
        if matches!(c.at, At::Addr(_) | At::Building(_) | At::Street(_)) && c.m.street.is_some() {
            let x = d.suffixes.get(d.streets[c.street as usize].suffix as u32);
            match m.dir {
                Some(M::Conflict) => notes.push(format!("Street direction differs: {}", p.parts.street)),
                Some(M::Inferred) if !x.is_empty() => notes.push(format!("Full street name is {}", p.parts.street)),
                _ => {}
            }
        }
        if m.street_type == Some(M::Conflict) {
            notes.push(format!("Street type differs: {}", p.parts.street));
        }
        match m.suburb {
            Some(M::Corrected) => notes.push(format!("Suburb corrected to {sub}")),
            Some(M::Alias) => notes.push(format!("Official suburb is {sub}")),
            Some(M::Conflict) => notes.push(format!("Found in nearby {sub} instead")),
            Some(M::Inferred) => notes.push(format!("No suburb given; assumed {sub}")),
            _ => {}
        }
        if matches!(m.postcode, Some(M::Conflict | M::Corrected)) {
            notes.push(format!("Postcode should be {}", p.parts.postcode));
        }
        if m.state == Some(M::Conflict) {
            notes.push(format!("State should be {}", p.parts.state));
        }
        notes.extend(m.why.iter().cloned());
        if let Some(w) = self.unused(&p, h).filter(|_| h.numbered()) {
            notes.push(format!("Ignored: {}", title(&w)));
        }
        if !h.numbered() && (!h.unit.is_empty() || h.level > 0) {
            let what = if h.unit.is_empty() { format!("Level {}", h.level) } else { format!("Unit {}", h.unit) };
            notes.push(format!("{what} was given without a street number"));
        }
        if let Some((_, w)) = &h.unread {
            notes.push(w.clone());
        }
        p.matched = Some(m.clone());
        p.notes = notes;
        // A search for an old name or number answers with the address as it is now.
        if let (Some(n), Some(id), true) = (p.replaced_by.take(), &p.id, matches!(c.at, At::Addr(_))) {
            let now = format!("Now {}", n.address);
            let mut notes: Vec<String> = p.notes.into_iter().filter(|x| *x != now).collect();
            notes.push(if n.address == p.address {
                "G-NAF has given this address a new id".into()
            } else {
                format!("{} is now {}", p.address, n.address)
            });
            return Place { matched: p.matched, former_id: Some(id.clone()), notes, ..*n };
        }
        p
    }
    /// Every version of an address that has had more than one id, oldest first.
    pub fn versions(&self, i: u32) -> &'static [Link] {
        let d = &self.d;
        let Ok(k) = d.link_of.binary_search_by_key(&i, |x| x[0]) else { return &[] };
        let g = d.links[d.link_of[k][1] as usize].group;
        &d.links[d.links.partition_point(|l| l.group < g)..d.links.partition_point(|l| l.group <= g)]
    }
    /// The current address that a retired one became.
    pub fn latest(&self, i: u32) -> Option<u32> {
        self.versions(i).last().map(|l| l.addr).filter(|n| *n != i && !self.d.addrs[*n as usize].retired())
    }

    // ---- places ----
    fn ll(lat: i32, lon: i32) -> LatLon {
        LatLon { lat: lat as f64 / 1e7, lon: lon as f64 / 1e7 }
    }
    pub fn id_text(a: &Addr) -> String {
        format!("{}{:09}", PIDS[(a.flags & 15) as usize], a.pid)
    }
    pub fn street_text(&self, s: &Street) -> String {
        let mut o = self.d.disp.get(s.disp).to_string();
        for x in [self.d.types.get(s.typ as u32), self.d.suffixes.get(s.suffix as u32)] {
            if !x.is_empty() {
                o.push(' ');
                o.push_str(&title(x));
            }
        }
        o
    }
    pub fn line(&self, p: &Parts) -> String {
        let mut o = String::new();
        if !p.unit.is_empty() {
            o.push_str(&p.unit);
            o.push_str(", ");
        }
        if !p.level.is_empty() {
            o.push_str(&p.level);
            o.push_str(", ");
        }
        if !p.lot.is_empty() && p.number.is_empty() {
            o.push_str(&format!("Lot {} ", p.lot));
        }
        for x in [&p.number, &p.street] {
            if !x.is_empty() {
                o.push_str(x);
                o.push(' ');
            }
        }
        let o = o.trim_end().trim_end_matches(',').to_string();
        let r =
            [p.suburb.as_str(), p.state.as_str(), p.postcode.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        if o.is_empty() { r } else { format!("{o}, {r}") }
    }
    fn region_parts(&self, l: u32, pc: u16) -> Parts {
        let x = &self.d.locs[l as usize];
        Parts {
            suburb: self.d.loc_disp.get(x.first).into(),
            state: STATES[x.state as usize].into(),
            postcode: if pc > 0 { format!("{pc:04}") } else { String::new() },
            ..Default::default()
        }
    }
    pub fn blank(kind: &'static str, location: LatLon, accuracy: &'static str, parts: Parts) -> Place {
        Place {
            id: None,
            kind,
            address: String::new(),
            location,
            accuracy,
            confidence: None,
            matched: None,
            notes: vec![],
            parts,
            distance_m: None,
            bounds: None,
            parcel: None,
            main_address_id: None,
            retired: false,
            replaced_by: None,
            former_id: None,
            name: None,
            category: None,
            street_address: None,
            address_source: None,
            source: None,
            nearest_address: None,
            osm_id: None,
        }
    }
    pub fn address(&self, i: u32) -> Place {
        let d = &self.d;
        let a = &d.addrs[i as usize];
        let s = &d.streets[d.street_of(i) as usize];
        let e = self.ext(a);
        let mut p = self.region_parts(s.loc, a.pc);
        p.street = self.street_text(s);
        p.building = title(e.g(8));
        p.lot = e.g(7).into();
        if a.num > 0 {
            p.number = format!("{}{}{}", e.g(0), a.num, e.g(1));
            if a.last > 0 {
                p.number.push_str(&format!("-{}{}", a.last, e.g(2)));
            }
        }
        let u = self.unit_text(a, &e);
        if !u.is_empty() || a.ftype > 0 {
            let t = title(d.ftypes.get(a.ftype as u32));
            p.unit = format!("{} {u}", if t.is_empty() { "Unit" } else { &t }).trim_end().into();
        }
        if a.level > 0 || a.ltype > 0 {
            let t = title(d.ltypes.get(a.ltype as u32));
            p.level = format!(
                "{} {}{}{}",
                if t.is_empty() { "Level" } else { &t },
                e.g(5),
                if a.level > 0 { a.level.to_string() } else { String::new() },
                e.g(6)
            )
            .trim_end()
            .into();
        }
        let mut o = Self::blank("address", Self::ll(a.lat, a.lon), GEO[a.geo as usize].1, p);
        o.address = self.line(&o.parts);
        o.id = Some(Self::id_text(a));
        o.parcel = Some(d.parcel.get(i).to_string()).filter(|x| !x.is_empty());
        if let Ok(k) = d.alias_of.binary_search_by_key(&i, |x| x[0]) {
            o.main_address_id = Some(Self::id_text(&d.addrs[d.alias_of[k][1] as usize]));
        }
        if a.retired() {
            o.retired = true;
            match self.latest(i) {
                Some(n) => {
                    let n = self.address(n);
                    o.notes.push(format!("Now {}", n.address));
                    o.replaced_by = Some(Box::new(n));
                }
                None => o.notes.push(RETIRED.into()),
            }
        }
        o
    }
    pub fn street(&self, i: u32) -> Place {
        let s = &self.d.streets[i as usize];
        let mut p = self.region_parts(s.loc, s.pc);
        p.street = self.street_text(s);
        let mut o = Self::blank("street", Self::ll(s.lat, s.lon), "street", p);
        o.address = self.line(&o.parts);
        o
    }
    pub fn suburb(&self, i: u32) -> Place {
        let l = &self.d.locs[i as usize];
        let mut o = Self::blank("suburb", Self::ll(l.lat, l.lon), "suburb", self.region_parts(i, l.pc));
        if l.pc == 0 {
            let mc = self.d.pcs.iter().filter(|p| p.loc == i).max_by_key(|p| p.count);
            if let Some(p) = mc {
                o.parts.postcode = format!("{:04}", p.pc);
            }
        }
        o.address = self.line(&o.parts);
        o.bounds = Some([l.w, l.s, l.e, l.n].map(|x| x as f64 / 1e7));
        o
    }
    pub fn postcode(&self, pc: u16) -> Option<Place> {
        let v = self.in_pc(pc);
        if v.is_empty() {
            return None;
        }
        let n: i64 = v.iter().map(|p| p.count.max(1) as i64).sum();
        let f = |g: fn(&PcLoc) -> i32| (v.iter().map(|p| g(p) as i64 * p.count.max(1) as i64).sum::<i64>() / n) as i32;
        let st = self.d.locs[v[0].loc as usize].state;
        let mut o = Self::blank(
            "postcode",
            Self::ll(f(|p| p.lat), f(|p| p.lon)),
            "postcode",
            Parts { state: STATES[st as usize].into(), postcode: format!("{pc:04}"), ..Default::default() },
        );
        o.address = self.line(&o.parts);
        Some(o)
    }
    fn in_pc(&self, pc: u16) -> &'static [PcLoc] {
        let p = self.d.pcs;
        let a = p.partition_point(|x| x.pc < pc);
        let b = a + p[a..].partition_point(|x| x.pc == pc);
        &p[a..b]
    }
    pub fn postcode_suburbs(&self, pc: u16) -> Vec<Place> {
        self.in_pc(pc)
            .iter()
            .map(|p| {
                let mut o = self.suburb(p.loc);
                o.parts.postcode = format!("{pc:04}");
                o.address = self.line(&o.parts);
                o
            })
            .collect()
    }
    /// Suburbs by postcode, name or the start of a name, one row for each suburb and postcode pair.
    pub fn suburbs_like(&self, q: &str, st: Option<u8>, limit: usize) -> Vec<Place> {
        let d = &self.d;
        let t = norm(q);
        if t.is_empty() {
            return vec![];
        }
        if t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit()) {
            return self
                .postcode_suburbs(digits(&t) as u16)
                .into_iter()
                .filter(|p| st.is_none_or(|s| p.parts.state == STATES[s as usize]))
                .take(limit)
                .collect();
        }
        let mut hit: Vec<(bool, u8, u32, u32)> = vec![]; // not a whole-name match, alias, size, suburb
        let from = {
            let (mut a, mut b) = (0, d.loc_names.len());
            while a < b {
                let m = (a + b) / 2;
                if d.loc_names.get(m as u32) < t.as_str() { a = m + 1 } else { b = m }
            }
            a
        };
        for i in from..d.loc_names.len() {
            let n = d.loc_names.get(i as u32);
            if !n.starts_with(&t) {
                break;
            }
            for k in self.loc_keys(i as u32) {
                let l = &d.locs[k.loc as usize];
                if k.alias < 2 && st.is_none_or(|s| s == l.state) {
                    hit.push((n != t, k.alias as u8, u32::MAX - l.count, k.loc));
                }
            }
        }
        if hit.is_empty() {
            let mut near = vec![];
            d.loc_typos.near(&t, &mut near);
            for i in near {
                for k in self.loc_keys(i) {
                    let l = &d.locs[k.loc as usize];
                    if k.alias < 2 && st.is_none_or(|s| s == l.state) {
                        hit.push((true, k.alias as u8, u32::MAX - l.count, k.loc));
                    }
                }
            }
        }
        hit.sort_unstable();
        let mut seen = vec![];
        let mut o = vec![];
        for (_, _, _, l) in hit {
            if o.len() >= limit {
                break;
            }
            if seen.contains(&l) {
                continue;
            }
            seen.push(l);
            let mut p: Vec<&PcLoc> = d.pcs.iter().filter(|p| p.loc == l).collect();
            p.sort_by_key(|p| std::cmp::Reverse(p.count));
            let total: u32 = p.iter().map(|p| p.count).sum();
            // A handful of stray records does not make a second postcode.
            for x in p.iter().enumerate().filter(|(i, x)| *i == 0 || x.count == 0 || x.count * 50 > total).map(|x| x.1) {
                let mut s = self.suburb(l);
                s.parts.postcode = format!("{:04}", x.pc);
                s.address = self.line(&s.parts);
                o.push(s);
            }
        }
        o.truncate(limit);
        o
    }
    pub fn by_id(&self, s: &str) -> Option<u32> {
        let k = crate::build::pid(s)?;
        let d = &self.d;
        d.by_pid
            .binary_search_by_key(&k, |i| {
                let a = &d.addrs[*i as usize];
                (a.flags & 15, a.pid)
            })
            .ok()
            .map(|i| d.by_pid[i])
    }

    pub fn reverse(&self, lat: f64, lon: f64, n: usize, max_m: f64) -> Vec<Place> {
        Near::search(self.d.points, lat, lon, n, max_m)
            .into_iter()
            .map(|(m, i)| Place { distance_m: Some((m * 10.0).round() / 10.0), ..self.address(i) })
            .collect()
    }

    /// Where two streets meet. Without a suburb there can be several. `wide` allows for big crossings whose houses
    /// stand well back. It can pair streets that never meet, so it is only for finding something else nearby.
    pub fn corners(&self, t: &[String], wide: bool) -> Vec<Place> {
        let trail = |w: &String| matches!(w.as_str(), "CNR" | "CORNER" | "INTERSECTION" | "JUNCTION" | "THE");
        let t = &t[..t.iter().rposition(|w| !trail(w)).map_or(0, |k| k + 1)];
        if let Some(p) = self.corner(t, wide) {
            return vec![p];
        }
        let i = t.iter().position(|w| !corner_word(w)).unwrap_or(0);
        let Some(k) = t[i..].iter().position(|w| w == "AND" || w == "/").map(|k| k + i) else { return vec![] };
        let clean = |v: &[String]| v.iter().filter(|x| !matches!(x.as_str(), "," | "/" | "-")).cloned().collect::<Vec<String>>();
        if t[i..].iter().any(|w| number(w).is_some_and(|n| n.0 < 200)) {
            return vec![];
        }
        let (a, b) = (clean(&t[i..k]), clean(&t[k + 1..]));
        let o = self.corners_anywhere(&a, &b, wide);
        if !o.is_empty() {
            return o;
        }
        // They may cross just outside the suburb that was given.
        for (w, st, pc) in tails(b, false) {
            for l in self.suburbs(&w).into_iter().filter(|l| l.start > 1 && l.pen < 6.0) {
                if self.region(l.loc, st, pc, &mut Match::default()) > 0.0 {
                    continue;
                }
                let x = &self.d.locs[l.loc as usize];
                let (la, lo) = (x.lat as f64 / 1e7, x.lon as f64 / 1e7);
                let km = |p: &Place| (p.location.lat - la).hypot((p.location.lon - lo) * la.to_radians().cos()) * 111.2;
                let near = self.corners_anywhere(&a, &w[..l.start], wide).into_iter().filter(|p| km(p) < 8.0);
                if let Some(mut p) = near.min_by(|p, q| km(p).total_cmp(&km(q))) {
                    p.confidence = Some(Confidence::Medium);
                    p.notes.push(format!("Found in nearby {} instead", p.parts.suburb));
                    return vec![p];
                }
            }
        }
        vec![]
    }
    fn corner(&self, t: &[String], wide: bool) -> Option<Place> {
        let mut i = 0;
        while t.get(i).is_some_and(corner_word) {
            i += 1;
        }
        let k = i + t[i..].iter().position(|w| w == "AND" || w == "/")?;
        if k == i || k + 1 >= t.len() || t[i..k].iter().any(|w| number(w).is_some()) || number(&t[k + 1]).is_some() {
            return None;
        }
        let clean = |v: &[String]| v.iter().filter(|x| !matches!(x.as_str(), "," | "/" | "-")).cloned().collect::<Vec<String>>();
        let left = clean(&t[i..k]);
        let d = &self.d;
        let mut best: Option<(f32, i64, u32, u32)> = None;
        for (w, st, pc) in tails(clean(&t[k + 1..]), false) {
            let mut near = vec![];
            for l in self.suburbs(&w) {
                if l.start == 0 {
                    continue;
                }
                let lp = l.pen + self.region(l.loc, st, pc, &mut Match::default());
                if lp > 20.0 {
                    continue;
                }
                let mut find = |w: &[String]| -> Vec<(u32, f32)> {
                    let mut o = vec![];
                    for r in self.street_readings(w) {
                        if r.pen > 1.0 {
                            continue;
                        }
                        // "Flinders and Elizabeth Streets"
                        let mut ids = vec![];
                        if let Some(x) = d.names.find(&r.text) {
                            ids.push((x, 0.0));
                        }
                        d.name_typos.near(&r.text, &mut near);
                        ids.extend(near.iter().map(|x| (*x, 9.0)));
                        for (id, p) in ids {
                            for k in self.keys_named(l.loc, id) {
                                o.push((k.street, p + self.form(k, &r, &mut Match::default())));
                            }
                        }
                    }
                    o
                };
                let mut rw = w[..l.start].to_vec();
                let e = rw.len() - 1;
                if e > 0
                    && !self.abbr.contains_key(rw[e].as_str())
                    && rw[e].ends_with('S')
                    && self.abbr.contains_key(&rw[e][..rw[e].len() - 1])
                {
                    rw[e].pop();
                }
                let mut left = left.clone();
                if left.last().is_some_and(|x| !self.abbr.contains_key(x.as_str())) && e > 0 && self.abbr.contains_key(rw[e].as_str()) {
                    left.push(rw[e].clone());
                }
                let (a, b) = (find(&left), find(&rw));
                for (x, p) in &a {
                    for (y, q) in &b {
                        if x == y {
                            continue;
                        }
                        let pen = lp + p + q;
                        if best.is_some_and(|z| z.0 < pen) || pen > 28.0 {
                            continue;
                        }
                        let Some((m, at)) = self.gap(*x, *y) else { continue };
                        let reach = if d.locs[l.loc as usize].count > 1000 { if wide { 11_000i64 } else { 6_000 } } else { 36_000 };
                        if m < reach.pow(2) && best.is_none_or(|z| (pen, m) < (z.0, z.1)) {
                            best = Some((pen, m, at, *y));
                        }
                    }
                }
            }
        }
        let (pen, _, a, y) = best?;
        Some(self.corner_at(a, y, pen))
    }
    /// The closest two streets come: the distance squared, and the address on the first where that is.
    pub fn gap(&self, x: u32, y: u32) -> Option<(i64, u32)> {
        let d = &self.d;
        let (mut m, mut at) = (i64::MAX, 0);
        let (h1, h2) = (d.houses(x), d.houses(y));
        let (s1, s2) = (h1.len() / 400 + 1, h2.len() / 400 + 1);
        for (n, u) in h1.iter().enumerate().step_by(s1) {
            for v in h2.iter().step_by(s2) {
                let z = (u.lat as i64 - v.lat as i64).pow(2) + (u.lon as i64 - v.lon as i64).pow(2);
                if z < m {
                    m = z;
                    at = d.streets[x as usize].first + n as u32;
                }
            }
        }
        (m < i64::MAX).then_some((m, at))
    }
    /// Streets that cross come close in one place. Streets a block apart come close all the way along.
    fn side_by_side(&self, x: u32, y: u32) -> bool {
        let d = &self.d;
        let (a, b) = (d.houses(x), d.houses(y));
        let (s1, s2) = (a.len() / 400 + 1, b.len() / 400 + 1);
        // Measured on known pairs: crossings span under 300 m at 90 m apart, parallel city streets over 1,200 m.
        // The wider pair catches streets like Collins and Bourke, whose houses never come that close.
        [(90.0, 330.0), (200.0, 900.0)].into_iter().any(|(gap, span)| {
            let gap = (gap / M_PER_UNIT).powi(2) as i64;
            let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            for u in a.iter().step_by(s1) {
                if b.iter().step_by(s2).any(|v| (u.lat as i64 - v.lat as i64).pow(2) + (u.lon as i64 - v.lon as i64).pow(2) < gap) {
                    lo = (lo.0.min(u.lat), lo.1.min(u.lon));
                    hi = (hi.0.max(u.lat), hi.1.max(u.lon));
                }
            }
            lo.0 <= hi.0 && ((hi.0 - lo.0) as f64).hypot((hi.1 - lo.1) as f64) * M_PER_UNIT > span
        })
    }
    /// The corner by address `a` and street `y`.
    pub fn corner_at(&self, a: u32, y: u32, pen: f32) -> Place {
        let d = &self.d;
        let x = d.street_of(a);
        let u = &d.addrs[a as usize];
        let v = d.houses(y).iter().min_by_key(|v| (u.lat as i64 - v.lat as i64).pow(2) + (u.lon as i64 - v.lon as i64).pow(2)).unwrap_or(u);
        let s = &d.streets[x as usize];
        let mut parts = self.region_parts(s.loc, s.pc);
        parts.street = format!("{} & {}", self.street_text(s), self.street_text(&d.streets[y as usize]));
        let mut p = Self::blank(
            "intersection",
            Self::ll(((u.lat as i64 + v.lat as i64) / 2) as i32, ((u.lon as i64 + v.lon as i64) / 2) as i32),
            "estimated",
            parts,
        );
        p.address = self.line(&p.parts);
        let aside = self.side_by_side(x, y);
        p.confidence = Some(if pen < 9.0 && !aside { Confidence::High } else { Confidence::Medium });
        p.notes.push("Placed between the closest addresses on each street".into());
        if aside {
            p.notes.push("These streets run beside each other and may not meet".into());
        }
        if pen >= 5.0 {
            p.notes.push(format!("Read as {}", p.address));
        }
        p
    }

    // ---- autocomplete ----
    pub fn suggest(&self, q: &str, limit: usize, places: bool) -> Vec<Place> {
        let mut t = tokens(q, true);
        t.truncate(20);
        let d = &self.d;
        let (h, i) = head(&t, 0);
        let w: Vec<&str> = t[i..].iter().map(String::as_str).filter(|x| !matches!(*x, "," | "/" | "-")).collect();
        if w.is_empty() {
            return if t.len() == 1 && t[0].len() == 4 {
                t[0].parse().ok().map(|p| self.postcode_suburbs(p)).unwrap_or_default().into_iter().take(limit).collect()
            } else {
                vec![]
            };
        }
        let mut pre = vec![String::new()];
        for (k, x) in w.iter().enumerate() {
            let full = if k > 0 { self.abbr.get(x).map(|t| d.types.get(*t as u32)).filter(|f| f != x) } else { None };
            let mut n = vec![];
            for p in &pre {
                for v in [full, Some(*x)].into_iter().flatten() {
                    n.push(if p.is_empty() { v.to_string() } else { format!("{p} {v}") });
                }
            }
            n.truncate(6);
            pre = n;
        }
        let sz = d.ac_max.len() / 2;
        let mut heap = std::collections::BinaryHeap::new();
        for p in &pre {
            let find = |after: bool| {
                let (mut a, mut b) = (0, d.ac.len());
                while a < b {
                    let m = (a + b) / 2;
                    let s = d.ac.get(m as u32);
                    if s < p.as_str() || after && s.starts_with(p.as_str()) { a = m + 1 } else { b = m }
                }
                a
            };
            let (mut l, mut r) = (find(false) + sz, find(true) + sz);
            while l < r {
                if l & 1 == 1 {
                    heap.push((d.ac_max[l], l));
                    l += 1;
                }
                if r & 1 == 1 {
                    r -= 1;
                    heap.push((d.ac_max[r], r));
                }
                l >>= 1;
                r >>= 1;
            }
        }
        let mut o: Vec<Place> = vec![];
        let mut spare = vec![];
        let mut ranged = vec![];
        let mut seen = vec![];
        let mut pulls = 0;
        while let Some((_, i)) = heap.pop() {
            if i < sz {
                for c in [2 * i, 2 * i + 1] {
                    if d.ac_max[c] > 0 {
                        heap.push((d.ac_max[c], c));
                    }
                }
                continue;
            }
            let r = d.ac_ref[i - sz];
            if seen.contains(&r) {
                continue;
            }
            seen.push(r);
            pulls += 1;
            if r >> 31 == 1 {
                if !h.numbered() {
                    o.push(self.suburb(r & 0x7fff_ffff));
                }
            } else if h.numbered() {
                let live = |at: &At| !matches!(at, At::Addr(a) | At::Building(a) if d.addrs[*a as usize].retired());
                if let Some((at, hp, nm, um)) = self.house(r, &h, None).filter(|x| live(&x.0)) {
                    // Exact numbers first. A range like 8-14 fills any gaps, unless it is on the other side of the road.
                    let to = if nm == M::Exact { &mut o } else { &mut ranged };
                    if hp < 9.0 && to.len() < limit {
                        to.push(self.place(
                            &Cand { at, street: r, pen: 0.0, m: Match { number: Some(nm), unit: um, ..Default::default() }, extra: vec![] },
                            &h,
                        ));
                    }
                } else if spare.len() < limit {
                    spare.push(r);
                }
            } else {
                o.push(self.street(r));
            }
            if o.len() >= limit || pulls > 400 {
                break;
            }
        }
        o.extend(ranged);
        o.truncate(limit);
        for p in o.iter_mut() {
            p.matched = None;
        }
        if let (Some(pl), false) = (self.places.as_ref().filter(|_| places), h.numbered()) {
            let near = pl.starts(&words(q).join(" "), limit);
            // Well-known places go next to the best suburb or above streets; the rest fill what is left.
            let known = near.iter().filter(|x| x.0 > 35).take(3).count();
            let top = near.first().is_some_and(|x| x.0 > 70) && o.first().is_none_or(|p| p.kind != "suburb");
            let k = !top as usize;
            o.truncate(limit - known.min(limit));
            for (i, x) in near.iter().take(known).enumerate() {
                o.insert((k + i).min(o.len()), self.spot(pl, x.1));
            }
            for x in near.iter().skip(known).take(limit.saturating_sub(o.len())) {
                o.push(self.spot(pl, x.1));
            }
            let mut seen = vec![];
            o.retain(|p| {
                let new = !seen.contains(&p.address);
                seen.push(p.address.clone());
                new
            });
            // "coles tunst": finish the last word, then read it as a search.
            if o.is_empty()
                && let Some((rest, last)) = q.trim_end().rsplit_once(' ')
                && last.len() >= 3
            {
                for w in pl.complete(last) {
                    if let Some(a) = self.landmarks(&format!("{rest} {w}"), limit, 20.0) {
                        o.extend(a.results);
                    }
                    if o.len() >= limit {
                        break;
                    }
                }
                o.truncate(limit);
            }
        }
        if o.is_empty() {
            o = if places { self.search(q, limit) } else { self.addresses(q, limit).0 }.results;
            o.retain(|p| !p.retired && p.matched.as_ref().is_none_or(|m| m.street != Some(M::NotFound)));
            if o.is_empty() {
                o = spare.into_iter().map(|s| self.street(s)).collect();
            }
        }
        o
    }
}

/// The stored form of a misspelt ordinal. "First" is kept as 1ST, which hides its spelling from the typo index.
fn ordinal(w: &str) -> Option<&'static str> {
    const WORDS: [&str; 10] = ["FIRST", "SECOND", "THIRD", "FOURTH", "FIFTH", "SIXTH", "SEVENTH", "EIGHTH", "NINTH", "TENTH"];
    WORDS.iter().find(|x| edits(w.as_bytes(), x.as_bytes(), 1) == 1).map(|x| canon(x))
}

/// Whether a is one or more whole words of b, but not all of it.
fn part_of(a: &str, b: &str) -> bool {
    a.len() < b.len()
        && b.match_indices(a)
            .any(|(i, _)| (i == 0 || b.as_bytes()[i - 1] == b' ') && (i + a.len() == b.len() || b.as_bytes()[i + a.len()] == b' '))
}

/// Text that `tokens` would change the meaning of: letters or digits it drops, and "36.5".
fn misread(q: &str) -> Option<(Confidence, String)> {
    let odd: String = q.chars().filter(|c| !c.is_ascii() && c.is_alphanumeric()).take(10).collect();
    if !odd.is_empty() {
        return Some((Confidence::Medium, format!("Characters not read: {odd}")));
    }
    // "3.02/36 Smith St" is unit 302, so only a number that a street follows counts.
    let w: Vec<&str> = q.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let i = w.iter().position(|w| {
        w.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && (a.to_string() + b).bytes().all(|c| c.is_ascii_digit()))
    })?;
    let next = w.get(i + 1)?;
    let unit = i > 0 && UNIT_WORDS.contains(&w[i - 1].to_ascii_uppercase().as_str());
    (!unit && next.starts_with(|c: char| c.is_ascii_alphabetic()))
        .then(|| (Confidence::Medium, format!("{} was read as {}", w[i], w[i].replace('.', ""))))
}
pub fn is_metro(p: &Parts) -> bool {
    METRO.contains(&(p.suburb.as_str(), p.state.as_str()))
}
/// Takes country, state and postcode off the end. A full state name may also be part of a place
/// (Mount Victoria), so that reading is kept too.
pub fn tails(mut w: Vec<String>, numbered: bool) -> Vec<(Vec<String>, Option<u8>, Option<u16>)> {
    let (mut st, mut pc) = (None, None);
    let mut other = None;
    loop {
        let n = w.len();
        if n == 0 {
            break;
        }
        if st.is_none()
            && let Some((s, k)) = state_tail(&w)
            && (n > k || pc.is_some() || w[n - 1].len() <= 3 && numbered)
        {
            if w[n - 1].len() > 3 {
                other = Some((w.clone(), None, pc));
            }
            st = Some(s);
            w.truncate(n - k);
            continue;
        }
        if n > 1 && matches!(w[n - 1].as_str(), "AUSTRALIA" | "AUS") {
            w.pop();
            continue;
        }
        let l = w[n - 1].as_str();
        let num = l.bytes().all(|b| b.is_ascii_digit());
        if pc.is_none() && num && (l.len() == 4 || l.len() == 3 && st == Some(2)) && (n > 1 || numbered || st.is_some() || other.is_none())
        {
            pc = l.parse().ok();
            if let Some(o) = &mut other
                && o.2.is_none()
            {
                o.2 = pc;
                o.0.retain(|x| x != l);
            }
            w.pop();
            continue;
        }
        break;
    }
    let mut o = vec![(w, st, pc)];
    o.extend(other);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn h(s: &str) -> (Head, String) {
        let t = tokens(s, true);
        let (h, i) = head(&t, 0);
        (h, t[i..].join(" "))
    }
    #[test]
    fn heads() {
        let n = |num, unit: &str, last| Head { num, unit: unit.into(), last, ..Default::default() };
        assert_eq!(h("36 Collins St"), (n(36, "", 0), "COLLINS ST".into()));
        assert_eq!(h("3/15-17 Collins St"), (n(15, "3", 17), "COLLINS ST".into()));
        assert_eq!(h("Unit 3, 15 Smith St"), (n(15, "3", 0), "SMITH ST".into()));
        assert_eq!(h("U3 15 Smith St"), (n(15, "3", 0), "SMITH ST".into()));
        assert_eq!(h("Shop G12/36 Smith St"), (n(36, "G12", 0), "SMITH ST".into()));
        assert_eq!(h("Level 2, 36 Smith St").0, Head { num: 36, level: 2, ..Default::default() });
        assert_eq!(h("12A Smith St").0, Head { num: 12, sfx: "A".into(), ..Default::default() });
        assert_eq!(h("12 5th Avenue"), (n(12, "", 0), "5TH AVENUE".into()));
        assert_eq!(h("Lot 7 Smith St").0.lot, "7");
        assert_eq!(h("Rear 36 Smith St"), (Head { spot: vec!["REAR".into()], ..n(36, "", 0) }, "SMITH ST".into()));
        assert!(h("36 1/2 Smith St").0.half);
        assert_eq!(h("Upper Heidelberg Rd"), (Head::default(), "UPPER HEIDELBERG RD".into()));
        assert!(h("PO Box 123 Richmond").0.po_box);
    }
    #[test]
    fn endings() {
        let t = |s: &str| tails(tokens(s, false), false);
        assert_eq!(t("RICHMOND VIC 3121"), [(vec!["RICHMOND".to_string()], Some(7), Some(3121))]);
        assert_eq!(t("RICHMOND 3121 VIC AUSTRALIA")[0], (vec!["RICHMOND".to_string()], Some(7), Some(3121)));
        assert!(t("MOUNT VICTORIA").iter().any(|x| x.0.len() == 2));
        assert_eq!(t("3000"), [(vec![], None, Some(3000))]);
    }
}
