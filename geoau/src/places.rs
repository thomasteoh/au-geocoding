//! Landmarks and businesses from OpenStreetMap, in a data file of their own so they can be refreshed without
//! touching the addresses. `build` reads the map file; `Places` answers lookups by name and by kind.
use crate::{build::Pool, file::*, search::Engine, text::*};
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use osmpbf::{Element, ElementReader, RelMemberType};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Spot {
    pub osm: u64, // OpenStreetMap id * 4 + 0 node, 1 way, 2 relation
    pub lat: i32,
    pub lon: i32,
    pub name: u32,
    pub suburb: u32,
    pub kind: u16,
    pub pc: u16,
    pub reach: u16, // half the longer side of its outline, in metres
    pub state: u8,
    pub rank: u8, // 0 to 100, how likely someone means this one
}
/// A name a place goes by.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Row {
    pub spot: u32,
    pub words: u16,
    pub alt: u16,
}

/// Tag, the words people use for it, the label shown, and a starting rank. The first match wins.
type Kind = (&'static str, &'static str, &'static str, &'static str, u8);
const KINDS: &[Kind] = &[
    ("aeroway", "aerodrome", "AIRPORT AERODROME AIRFIELD", "airport", 45),
    ("aeroway", "terminal", "AIRPORT TERMINAL", "airport terminal", 30),
    ("railway", "station", "STATION TRAIN RAILWAY METRO", "train station", 50),
    ("railway", "halt", "STATION TRAIN RAILWAY", "train station", 35),
    ("amenity", "university", "UNIVERSITY UNI CAMPUS", "university", 45),
    ("amenity", "college", "COLLEGE TAFE CAMPUS", "college", 25),
    ("amenity", "hospital", "HOSPITAL", "hospital", 40),
    ("amenity", "school", "SCHOOL", "school", 20),
    ("amenity", "kindergarten", "KINDERGARTEN KINDER PRESCHOOL", "kindergarten", 12),
    ("amenity", "childcare", "CHILDCARE CHILD CARE DAYCARE", "childcare", 10),
    ("amenity", "fuel", "PETROL SERVICE STATION SERVO FUEL GAS", "petrol station", 14),
    ("amenity", "cafe", "CAFE COFFEE", "cafe", 10),
    ("amenity", "restaurant", "RESTAURANT", "restaurant", 10),
    ("amenity", "fast_food", "FAST FOOD TAKEAWAY RESTAURANT", "fast food", 10),
    ("amenity", "pub", "PUB HOTEL BAR", "pub", 14),
    ("amenity", "bar", "BAR PUB", "bar", 10),
    ("amenity", "pharmacy", "PHARMACY CHEMIST", "pharmacy", 12),
    ("amenity", "post_office", "POST OFFICE AUSTRALIA AUSPOST", "post office", 14),
    ("amenity", "doctors", "DOCTOR DOCTORS GP MEDICAL CLINIC", "medical clinic", 10),
    ("amenity", "clinic", "CLINIC MEDICAL CENTRE", "medical clinic", 12),
    ("amenity", "dentist", "DENTIST DENTAL", "dentist", 9),
    ("amenity", "veterinary", "VET VETERINARY CLINIC", "vet", 10),
    ("amenity", "library", "LIBRARY", "library", 20),
    ("amenity", "police", "POLICE STATION", "police station", 18),
    ("amenity", "fire_station", "FIRE STATION BRIGADE CFA", "fire station", 14),
    ("amenity", "townhall", "TOWN HALL COUNCIL", "town hall", 22),
    ("amenity", "courthouse", "COURT COURTHOUSE", "courthouse", 22),
    ("amenity", "place_of_worship", "CHURCH TEMPLE MOSQUE SYNAGOGUE", "place of worship", 12),
    ("amenity", "theatre", "THEATRE THEATER", "theatre", 25),
    ("amenity", "arts_centre", "ARTS CENTRE", "arts centre", 25),
    ("amenity", "cinema", "CINEMA CINEMAS MOVIES", "cinema", 20),
    ("amenity", "ferry_terminal", "FERRY TERMINAL WHARF", "ferry terminal", 25),
    ("amenity", "bus_station", "BUS STATION INTERCHANGE", "bus station", 25),
    ("amenity", "parking", "PARKING CAR PARK CARPARK", "car park", 6),
    ("amenity", "atm", "ATM", "ATM", 3),
    ("amenity", "bank", "BANK", "bank", 10),
    ("amenity", "toilets", "TOILETS TOILET", "public toilet", 3),
    ("amenity", "community_centre", "COMMUNITY CENTRE HALL", "community centre", 12),
    ("amenity", "nursing_home", "AGED CARE NURSING HOME", "aged care home", 12),
    ("amenity", "marketplace", "MARKET", "market", 28),
    ("amenity", "", "", "", 6),
    ("shop", "mall", "SHOPPING CENTRE MALL PLAZA SHOPS", "shopping centre", 38),
    ("shop", "supermarket", "SUPERMARKET GROCERY GROCERIES", "supermarket", 16),
    ("shop", "department_store", "DEPARTMENT STORE", "department store", 16),
    ("shop", "doityourself", "HARDWARE STORE", "hardware store", 14),
    ("shop", "hardware", "HARDWARE STORE", "hardware store", 12),
    ("shop", "alcohol", "BOTTLE SHOP BOTTLESHOP LIQUOR", "bottle shop", 10),
    ("shop", "bakery", "BAKERY", "bakery", 9),
    ("shop", "chemist", "CHEMIST PHARMACY", "pharmacy", 12),
    ("shop", "yes", "SHOP", "shop", 7),
    ("shop", "vacant", "-", "", 0),
    ("shop", "", "SHOP STORE", "", 8),
    ("leisure", "stadium", "STADIUM OVAL GROUND ARENA", "stadium", 42),
    ("leisure", "sports_centre", "SPORTS CENTRE GYM", "sports centre", 20),
    ("leisure", "fitness_centre", "GYM FITNESS CENTRE", "gym", 9),
    ("leisure", "golf_course", "GOLF COURSE CLUB", "golf course", 22),
    ("leisure", "park", "PARK RESERVE GARDENS", "park", 18),
    ("leisure", "garden", "GARDEN GARDENS", "garden", 18),
    ("leisure", "nature_reserve", "RESERVE NATURE PARK", "nature reserve", 20),
    ("leisure", "marina", "MARINA", "marina", 20),
    ("leisure", "playground", "PLAYGROUND", "playground", 6),
    ("leisure", "pitch", "OVAL PITCH GROUND", "sports ground", 6),
    ("leisure", "", "", "", 8),
    ("tourism", "hotel", "HOTEL", "hotel", 20),
    ("tourism", "motel", "MOTEL", "motel", 14),
    ("tourism", "museum", "MUSEUM", "museum", 35),
    ("tourism", "gallery", "GALLERY ART", "gallery", 25),
    ("tourism", "zoo", "ZOO WILDLIFE", "zoo", 40),
    ("tourism", "theme_park", "THEME PARK", "theme park", 40),
    ("tourism", "attraction", "ATTRACTION", "attraction", 30),
    ("tourism", "viewpoint", "LOOKOUT VIEWPOINT", "lookout", 15),
    ("tourism", "caravan_site", "CARAVAN PARK HOLIDAY", "caravan park", 16),
    ("tourism", "camp_site", "CAMPING CAMP CAMPGROUND", "campground", 12),
    ("tourism", "information", "-", "", 0),
    ("tourism", "artwork", "ARTWORK SCULPTURE STATUE", "artwork", 8),
    ("tourism", "", "ACCOMMODATION", "", 10),
    ("healthcare", "", "MEDICAL CLINIC", "health service", 9),
    ("boundary", "national_park", "NATIONAL PARK", "national park", 40),
    ("boundary", "protected_area", "RESERVE PARK", "protected area", 20),
    ("natural", "beach", "BEACH", "beach", 28),
    ("natural", "peak", "MOUNT MOUNTAIN PEAK", "mountain", 20),
    ("natural", "bay", "BAY", "bay", 15),
    ("natural", "water", "LAKE", "lake", 18),
    ("waterway", "waterfall", "WATERFALL FALLS", "waterfall", 22),
    ("place", "square", "SQUARE", "square", 28),
    ("place", "island", "ISLAND", "island", 25),
    ("place", "islet", "ISLAND", "island", 10),
    ("historic", "", "HISTORIC", "historic place", 14),
    ("man_made", "lighthouse", "LIGHTHOUSE", "lighthouse", 28),
    ("man_made", "pier", "PIER JETTY WHARF", "pier", 18),
    ("man_made", "bridge", "BRIDGE", "bridge", 20),
    ("man_made", "tower", "TOWER", "tower", 18),
    ("landuse", "retail", "SHOPPING CENTRE SHOPS", "shopping area", 26),
    ("landuse", "commercial", "BUSINESS PARK", "business area", 15),
    ("landuse", "industrial", "INDUSTRIAL ESTATE", "industrial area", 12),
    ("landuse", "cemetery", "CEMETERY", "cemetery", 20),
    ("landuse", "military", "BASE BARRACKS", "military site", 18),
    ("landuse", "winter_sports", "SNOW RESORT", "ski resort", 25),
    ("office", "", "OFFICE", "office", 9),
    ("club", "", "CLUB", "club", 9),
    ("craft", "", "", "", 7),
    ("building", "", "BUILDING", "building", 12),
];
/// Chains whose map entry carries only a `brand`.
const BRAND: Kind = ("brand", "", "", "business", 8);

/// Words that add nothing when matching a name.
fn noise(w: &str) -> bool {
    matches!(w, "THE" | "OF" | "AND" | "IN" | "AT" | "ON" | "FOR" | "A")
}
/// Letters without their marks: "Uluṟu Café" is typed as "Uluru Cafe".
pub fn plain(s: &str) -> std::borrow::Cow<'_, str> {
    if s.is_ascii() {
        return s.into();
    }
    const MARKED: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("çćč", 'c'),
        ("èéêëēėęě", 'e'),
        ("ìíîïīį", 'i'),
        ("ñńňṉṇŋ", 'n'),
        ("òóôõöøōő", 'o'),
        ("ùúûüūůű", 'u'),
        ("ýÿ", 'y'),
        ("śšşș", 's'),
        ("žźż", 'z'),
        ("ḻłḷ", 'l'),
        ("ṟřṛ", 'r'),
        ("ṯťṭ", 't'),
        ("ḏđḍ", 'd'),
        ("ğḡ", 'g'),
    ];
    s.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| {
            let l = c.to_lowercase().next().unwrap_or(c);
            MARKED.iter().find(|m| m.0.contains(l)).map_or(c, |m| m.1)
        })
        .collect::<String>()
        .into()
}
/// The words of a name or query as they are indexed, with one spelling for each.
pub fn words(s: &str) -> Vec<String> {
    let w: Vec<String> = tokens(&plain(s), false)
        .into_iter()
        .map(|w| {
            match w.as_str() {
                "STREET" => "ST",
                "ROAD" => "RD",
                "AVENUE" | "AV" => "AVE",
                "SQ" => "SQUARE",
                "CENTER" | "CTR" | "CNTR" => "CENTRE",
                "UNI" => "UNIVERSITY",
                "HWY" => "HIGHWAY",
                "STN" => "STATION",
                "INTL" => "INTERNATIONAL",
                "VIC" => "VICTORIA",
                "MACCAS" => "MCDONALDS",
                "WOOLIES" => "WOOLWORTHS",
                "OFFICEWORK" => "OFFICEWORKS",
                x => x,
            }
            .to_string()
        })
        .collect();
    let k: Vec<String> = w.iter().filter(|x| !noise(x)).cloned().collect();
    if k.is_empty() { w } else { k }
}

struct Found {
    /// Its own street address as mapped: number and street.
    addr: Option<String>,
    /// Where it came from: an index into the sources, 0 for the map.
    src: u8,
    osm: u64,
    kind: Kind,
    label: String,
    names: Vec<String>,
    rank: u8,
    at: Shape,
}
enum Shape {
    Point(i32, i32),
    Nodes(Vec<i64>),
    Ways(Vec<i64>),
}
fn describe<'a>(osm: u64, tags: impl Iterator<Item = (&'a str, &'a str)>, at: impl FnOnce() -> Shape) -> Option<Found> {
    let t: Vec<(&str, &str)> = tags.collect();
    let g = |k: &str| t.iter().find(|x| x.0 == k).map(|x| x.1.trim()).filter(|v| !v.is_empty());
    let brand = g("brand");
    let first = g("name").or(brand).or(g("official_name"))?;
    if t.iter().any(|(k, _)| k.starts_with("disused:") || k.starts_with("abandoned:") || k.starts_with("demolished:"))
        && g("wikidata").is_none()
        || g("proposed").is_some()
        || g("railway") == Some("proposed")
    {
        return None;
    }
    let kind = *KINDS
        .iter()
        .find(|k| g(k.0).is_some_and(|v| if k.1.is_empty() { v != "no" && v != "vacant" } else { v == k.1 }))
        .or(brand.map(|_| &BRAND))?;
    if kind.2 == "-" {
        return None;
    }
    let label = if kind.3.is_empty() { g(kind.0).unwrap_or("").replace('_', " ") } else { kind.3.to_string() };
    let mut names: Vec<String> = vec![first.into()];
    for k in ["alt_name", "official_name", "short_name", "name:en", "loc_name", "old_name", "iata", "brand"] {
        for v in g(k).into_iter().flat_map(|v| v.split(';')).map(str::trim).filter(|v| !v.is_empty()) {
            if !names.iter().any(|n| words(n) == words(v)) {
                names.push(v.into());
            }
        }
    }
    // "Sydney (Kingsford Smith) Airport" is Sydney Airport to most people.
    if let (Some(a), Some(b)) = (first.find('('), first.find(')'))
        && a < b
        && a > 0
    {
        names.push(format!("{}{}", &first[..a], &first[b + 1..]));
    }
    if kind.3 == "train station" && !first.to_lowercase().contains("station") {
        names.push(format!("{first} Station"));
    }
    let addr = g("addr:housenumber").zip(g("addr:street")).map(|(n, s)| {
        let n = n.split([';', ',']).next().unwrap_or(n);
        format!("{} {s}", n.rsplit('/').next().unwrap_or(n).trim())
    });
    let mut rank = kind.4 as u32;
    if g("wikidata").is_some() {
        rank += 18;
    }
    if g("wikipedia").is_some() {
        rank += 12;
    }
    if g("iata").is_some() {
        rank += 20;
    }
    if g("tourism") == Some("attraction") && kind.0 != "tourism" {
        rank += 10;
    }
    Some(Found { addr, src: 0, osm, kind, label, names, rank: rank.min(100) as u8, at: at() })
}
fn e7(v: f64) -> i32 {
    (v * 1e7).round() as i32
}

/// Facts gathered once from other open data by `scripts/enrich.py`. They are laid over the map each time it is
/// refreshed, so a refresh doesn't lose them. Tab-separated lines, best source first for each place:
/// `s  number  name of source`, `a  map id  name  source  address`, `k  map id  name  tag  value` for a better idea of what
/// a place is, and `n  name  tag  value  lat  lon  source  address` for a place the map lacks.
#[derive(Default)]
struct Extra {
    sources: Vec<String>,
    addr: FxHashMap<u64, Vec<(String, u8, String)>>,
    kind: FxHashMap<u64, (String, Kind)>,
    new: Vec<Found>,
}
impl Extra {
    fn read(p: &Path) -> Result<Self> {
        let mut x = Extra { sources: vec!["OpenStreetMap".into()], ..Default::default() };
        let t = std::fs::read_to_string(p).with_context(|| format!("opening {}", p.display()))?;
        for (i, l) in t.lines().enumerate() {
            let f: Vec<&str> = l.split('\t').collect();
            let src = |s: &str| s.parse::<u8>().ok().filter(|s| *s > 0 && (*s as usize) < x.sources.len());
            let kind = |k: &str, v: &str| KINDS.iter().find(|x| x.0 == k && (x.1 == v || x.1.is_empty())).filter(|x| x.2 != "-").copied();
            let ok = match f[..] {
                ["s", n, name] if n.parse() == Ok(x.sources.len()) => {
                    x.sources.push(name.into());
                    Some(())
                }
                ["a", id, name, s, a] => {
                    id.parse().ok().zip(src(s)).map(|(id, s)| x.addr.entry(id).or_default().push((name.into(), s, a.into())))
                }
                ["k", id, name, k, v] => id.parse().ok().zip(kind(k, v)).map(|(id, k)| {
                    x.kind.insert(id, (name.into(), k));
                }),
                ["n", name, k, v, la, lo, s, a] => (|| {
                    let kind = kind(k, v)?;
                    let (la, lo, src) = (la.parse().ok()?, lo.parse().ok()?, src(s)?);
                    let osm = (x.new.len() as u64) << 2 | 3;
                    x.new.push(Found {
                        addr: Some(a.into()),
                        src,
                        osm,
                        kind,
                        label: if kind.3.is_empty() { v.replace('_', " ") } else { kind.3.into() },
                        names: vec![name.into()],
                        // Behind the same kind of place on the map.
                        rank: kind.4.saturating_sub(2),
                        at: Shape::Point(e7(la), e7(lo)),
                    });
                    Some(())
                })(),
                _ => None,
            };
            ok.with_context(|| format!("{} line {}: {l}", p.display(), i + 1))?;
        }
        Ok(x)
    }
}
/// The current G-NAF address this text names, if it is close enough to the place to be its own.
fn settle(e: &Engine, text: &str, la: i32, lo: i32, reach: u16) -> Option<String> {
    use crate::{reverse::M_PER_UNIT, search::M};
    let far = |p: &crate::search::Place| {
        let y = (e7(p.location.lat) - la) as f64;
        (y.hypot((e7(p.location.lon) - lo) as f64 * (la as f64 / 1e7).to_radians().cos())) * M_PER_UNIT
    };
    let good = |p: &crate::search::Place| {
        p.kind == "address"
            && !p.retired
            && p.matched
                .as_ref()
                .is_some_and(|m| matches!(m.number, Some(M::Exact | M::InRange)) && matches!(m.street, Some(M::Exact | M::Alias)))
            && far(p) < 300.0 + 2.0 * reach as f64
    };
    e.addresses(text, 3).0.results.into_iter().find(good).map(|p| p.address)
}

/// Fails if the file of other facts can't be read.
pub fn check_extra(p: &Path) -> Result<()> {
    Extra::read(p).map(|_| ())
}
/// The day a map was made, as its header says, such as "28 December 2026". Failing that, the day of the file.
pub fn map_date(p: &Path) -> Result<String> {
    let mut b = osmpbf::BlobReader::from_path(p).with_context(|| format!("opening {}", p.display()))?;
    let head = b.next().with_context(|| format!("{} is empty", p.display()))??.to_headerblock()?;
    let at = match head.osmosis_replication_timestamp() {
        Some(t) => t,
        None => std::fs::metadata(p)?.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64,
    };
    let c = rusqlite::Connection::open_in_memory()?;
    let (d, m, y): (u32, u32, String) = c.query_row(
        "SELECT CAST(strftime('%d',?1,'unixepoch') AS INTEGER),CAST(strftime('%m',?1,'unixepoch') AS INTEGER),strftime('%Y',?1,'unixepoch')",
        [at],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    const M: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    Ok(format!("{d} {} {y}", M[m as usize - 1]))
}
pub fn build(e: &Engine, map: &Path, extra: Option<&Path>, out: &Path, release: &str) -> Result<()> {
    let t0 = std::time::Instant::now();
    let log = |m: String| eprintln!("[{:>5.1}s] {m}", t0.elapsed().as_secs_f32());
    let read = || ElementReader::from_path(map).with_context(|| format!("opening {}", map.display()));
    let join = |mut a: Vec<Found>, b: Vec<Found>| {
        a.extend(b);
        a
    };
    let mut extra =
        extra.map(Extra::read).transpose()?.unwrap_or_else(|| Extra { sources: vec!["OpenStreetMap".into()], ..Default::default() });
    // Everything with a name and a kind we know, with the shapes still as references.
    let mut found = read()?.par_map_reduce(
        |x| {
            match &x {
                Element::Node(n) => describe((n.id() as u64) << 2, n.tags(), || Shape::Point(e7(n.lat()), e7(n.lon()))),
                Element::DenseNode(n) => describe((n.id() as u64) << 2, n.tags(), || Shape::Point(e7(n.lat()), e7(n.lon()))),
                Element::Way(w) => describe((w.id() as u64) << 2 | 1, w.tags(), || Shape::Nodes(w.refs().collect())),
                Element::Relation(r) => describe((r.id() as u64) << 2 | 2, r.tags(), || {
                    let inner = |m: &osmpbf::RelMember| m.role().is_ok_and(|x| x == "inner");
                    Shape::Ways(r.members().filter(|m| m.member_type == RelMemberType::Way && !inner(m)).map(|m| m.member_id).collect())
                }),
            }
            .into_iter()
            .collect::<Vec<_>>()
        },
        Vec::new,
        join,
    )?;
    found.sort_by_key(|f| f.osm);
    log(format!("{} named places", found.len()));
    for f in &mut found {
        if let Some((_, k)) = extra.kind.get(&f.osm).filter(|k| k.0 == f.names[0]) {
            f.rank = f.rank.saturating_sub(f.kind.4).saturating_add(k.4).min(100);
            (f.kind, f.label) = (*k, k.3.into());
        }
    }
    found.append(&mut extra.new);
    let want: FxHashSet<i64> = found.iter().flat_map(|f| if let Shape::Ways(w) = &f.at { &w[..] } else { &[] }).copied().collect();
    let ways: FxHashMap<i64, Vec<i64>> = read()?.par_map_reduce(
        |x| match x {
            Element::Way(w) if want.contains(&w.id()) => FxHashMap::from_iter([(w.id(), w.refs().collect())]),
            _ => FxHashMap::default(),
        },
        FxHashMap::default,
        |a, b| {
            let (mut a, b) = if a.len() > b.len() { (a, b) } else { (b, a) };
            a.extend(b);
            a
        },
    )?;
    for f in &mut found {
        if let Shape::Ways(w) = &f.at {
            f.at = Shape::Nodes(w.iter().filter_map(|w| ways.get(w)).flatten().copied().collect());
        }
    }
    let mut ids: Vec<i64> = found.iter().flat_map(|f| if let Shape::Nodes(n) = &f.at { &n[..] } else { &[] }).copied().collect();
    ids.par_sort_unstable();
    ids.dedup();
    log(format!("{} outline points to find", ids.len()));
    let pts: Vec<std::sync::atomic::AtomicU64> = (0..ids.len()).map(|_| Default::default()).collect();
    let set = |id: i64, la: f64, lo: f64| {
        if let Ok(i) = ids.binary_search(&id) {
            pts[i].store((e7(la) as u32 as u64) << 32 | e7(lo) as u32 as u64, std::sync::atomic::Ordering::Relaxed);
        }
    };
    read()?.par_map_reduce(
        |x| match &x {
            Element::Node(n) => set(n.id(), n.lat(), n.lon()),
            Element::DenseNode(n) => set(n.id(), n.lat(), n.lon()),
            _ => {}
        },
        || (),
        |_, _| (),
    )?;
    let point = |id: &i64| {
        let v = pts[ids.binary_search(id).ok()?].load(std::sync::atomic::Ordering::Relaxed);
        (v != 0).then_some(((v >> 32) as u32 as i32, v as u32 as i32))
    };
    // The middle of the outline, and its size.
    let placed: Vec<(Found, i32, i32, u16)> = found
        .into_par_iter()
        .filter_map(|f| {
            let (la, lo, reach) = match &f.at {
                Shape::Point(a, b) => (*a, *b, 0),
                Shape::Nodes(n) => {
                    let p: Vec<(i32, i32)> = n.iter().filter_map(point).collect();
                    let (a, b) = (p.iter().map(|x| x.0).min()?, p.iter().map(|x| x.0).max()?);
                    let (c, d) = (p.iter().map(|x| x.1).min()?, p.iter().map(|x| x.1).max()?);
                    let m = ((b - a) as f64).max((d - c) as f64 * 0.8) * crate::reverse::M_PER_UNIT / 2.0;
                    (a + (b - a) / 2, c + (d - c) / 2, m.min(65535.0) as u16)
                }
                Shape::Ways(_) => unreachable!(),
            };
            Some((f, la, lo, reach))
        })
        .collect();
    log(format!("{} placed", placed.len()));
    // Which suburb each is in, from the closest address.
    let mut all: Vec<(Spot, Found, String, Option<(String, u8)>)> = placed
        .into_par_iter()
        .filter_map(|(f, la, lo, reach)| {
            let p = e.reverse(la as f64 / 1e7, lo as f64 / 1e7, 1, 100_000.0).pop()?;
            // A name shared with the suburb around it says more when the thing is big or well known.
            let rank = (f.rank as u32 + (reach as u32 / 150).min(6)).min(100) as u8;
            let s = Spot {
                osm: f.osm,
                lat: la,
                lon: lo,
                pc: p.parts.postcode.parse().unwrap_or(0),
                state: STATES.iter().position(|s| *s == p.parts.state)? as u8,
                reach,
                rank,
                ..Default::default()
            };
            // Its street address, from the map or else the first other source whose address holds up.
            let at = format!("{} {} {}", p.parts.suburb, p.parts.state, p.parts.postcode);
            let own = f.addr.iter().flat_map(|a| if f.src == 0 { vec![format!("{a}, {at}")] } else { vec![a.clone()] }).map(|a| (a, f.src));
            let other = extra.addr.get(&f.osm).into_iter().flatten().filter(|x| x.0 == f.names[0]).map(|x| (x.2.clone(), x.1));
            let addr = own.chain(other).find_map(|(a, s)| Some((settle(e, &a, la, lo, reach)?, s)));
            (f.src == 0 || addr.is_some()).then_some((s, f, p.parts.suburb, addr))
        })
        .collect();
    all.par_sort_by(|a, b| (b.0.rank, a.0.osm).cmp(&(a.0.rank, b.0.osm)));
    // The map often draws one place several times: a point, an outline and each platform.
    let mut seen: FxHashMap<(String, &str), Vec<(i32, i32, u16)>> = FxHashMap::default();
    let mut named: FxHashMap<String, Vec<(i32, i32, u16)>> = FxHashMap::default();
    for (s, f, ..) in all.iter().filter(|x| x.1.src == 0) {
        named.entry(words(&f.names[0]).join(" ")).or_default().push((s.lat, s.lon, s.reach));
    }
    let before = all.len();
    all.retain(|(s, f, ..)| {
        let v = seen.entry((words(&f.names[0]).join(" "), f.kind.2.split(' ').next().unwrap_or(""))).or_default();
        let near = |x: &(i32, i32, u16)| {
            let y = (x.0 - s.lat) as f64 * crate::reverse::M_PER_UNIT;
            let z = (x.1 - s.lon) as f64 * crate::reverse::M_PER_UNIT * 0.8;
            y.hypot(z) < 120.0 + x.2 as f64 + if f.kind.4 >= 30 { 250.0 } else { 0.0 }
        };
        // Another source may call a mapped cafe a restaurant.
        let twin = f.src > 0 && named.get(&words(&f.names[0]).join(" ")).is_some_and(|v| v.iter().any(|x| near(&(x.0, x.1, x.2 + 180))));
        let dup = twin || v.iter().any(near);
        v.push((s.lat, s.lon, s.reach));
        !dup
    });
    log(format!("{} repeats dropped, {} left", before - all.len(), all.len()));

    let (mut names, mut subs, mut kinds, mut vocab) = (Pool::with_empty(), Pool::with_empty(), Pool::with_empty(), Pool::with_empty());
    let mut kind_words: Vec<Vec<u32>> = vec![vec![]];
    let (mut addrs, mut addr, mut from, mut whence) = (Pool::with_empty(), vec![], vec![], vec![]);
    let (mut spots, mut rows, mut post, mut ac) = (vec![], vec![], Vec::<(u32, u32)>::new(), Vec::<(String, u32, u32)>::new());
    for (mut s, f, sub, street) in all {
        let n = spots.len() as u32;
        whence.push(f.src);
        from.push(street.as_ref().map_or(0, |x| x.1));
        addr.push(street.map_or(0, |x| addrs.id(&x.0)));
        s.name = names.id(&f.names[0]);
        s.suburb = subs.id(&sub);
        s.kind = kinds.id(&f.label) as u16;
        if s.kind as usize == kind_words.len() {
            let w = format!("{} {}", f.kind.2, f.label);
            kind_words.push(words(&w).iter().map(|w| vocab.id(w)).collect());
        }
        for (k, name) in f.names.iter().enumerate() {
            let w = words(name);
            let mut u: Vec<u32> = w.iter().map(|w| vocab.id(w)).collect();
            u.sort_unstable();
            u.dedup();
            if u.is_empty() {
                continue;
            }
            let r = rows.len() as u32;
            rows.push(Row { spot: n, words: u.len() as u16, alt: k as u16 });
            post.extend(u.iter().map(|w| (*w, r << 1)));
            post.extend(kind_words[s.kind as usize].iter().filter(|w| !u.contains(w)).map(|w| (*w, r << 1 | 1)));
            if s.rank >= 8 {
                ac.push((w.join(" "), n, s.rank as u32 + 1));
            }
        }
        spots.push(s);
    }
    // Words in order, so that a prefix is a range and a typo index can be built.
    let mut order: Vec<u32> = (0..vocab.v.len() as u32).collect();
    order.sort_by(|a, b| vocab.v[*a as usize].cmp(&vocab.v[*b as usize]));
    let mut new = vec![0u32; order.len()];
    for (i, o) in order.iter().enumerate() {
        new[*o as usize] = i as u32;
    }
    let vocab: Vec<String> = order.iter().map(|o| vocab.v[*o as usize].clone()).collect();
    post.iter_mut().for_each(|p| p.0 = new[p.0 as usize]);
    post.par_sort_unstable();
    post.dedup();
    let mut at = vec![0u32; vocab.len() + 1];
    for p in &post {
        at[p.0 as usize + 1] += 1;
    }
    for i in 1..at.len() {
        at[i] += at[i - 1];
    }
    ac.par_sort();
    ac.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let mut w = Writer::new(out)?;
    w.put("spots", &spots)?;
    w.put("rows", &rows)?;
    w.put("addr", &addr)?;
    w.put("addr_from", &from)?;
    w.put("from", &whence)?;
    w.strs("addrs", &addrs.v)?;
    w.strs("sources", &extra.sources)?;
    w.put("post", &post.iter().map(|p| p.1).collect::<Vec<_>>())?;
    w.put("post_at", &at)?;
    for (n, v) in [("names", &names.v), ("subs", &subs.v), ("kinds", &kinds.v), ("vocab", &vocab)] {
        w.strs(n, v)?;
    }
    let (a, b) = typo_index(&vocab);
    w.put("vt_top", &a)?;
    w.put("vt_k", &b)?;
    w.strs("ac", &ac.iter().map(|a| a.0.clone()).collect::<Vec<_>>())?;
    w.put("ac_ref", &ac.iter().map(|a| a.1).collect::<Vec<_>>())?;
    w.put("ac_rank", &ac.iter().map(|a| a.2).collect::<Vec<_>>())?;
    w.strs("meta", &[release.to_string()])?;
    w.finish()?;
    for (i, s) in extra.sources.iter().enumerate() {
        let n = |v: &[u8]| v.iter().zip(&addr).filter(|x| *x.0 as usize == i && (*x.1 > 0 || i > 0)).count();
        log(format!("{s}: {} street addresses, {} places added", n(&from), if i > 0 { n(&whence) } else { 0 }));
    }
    log(format!("{} places, {} names, {} words, {} MB", spots.len(), rows.len(), vocab.len(), std::fs::metadata(out)?.len() / 1_000_000));
    Ok(())
}

pub struct Places {
    pub spots: &'static [Spot],
    /// Street addresses, and which source gave the address and the place itself.
    addr: &'static [u32],
    addr_from: &'static [u8],
    from: &'static [u8],
    addrs: Strs,
    sources: Strs,
    rows: &'static [Row],
    post: &'static [u32],
    post_at: &'static [u32],
    pub names: Strs,
    pub subs: Strs,
    pub kinds: Strs,
    vocab: Strs,
    typos: Typos,
    ac: Strs,
    ac_ref: &'static [u32],
    ac_rank: &'static [u32],
    /// The date of the map.
    pub meta: Strs,
    by_osm: std::sync::OnceLock<Vec<u32>>,
}
/// One place that fits the words, and how badly.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub spot: u32,
    pub pen: f32,
    /// Every word of the place's name was in the query.
    pub whole: bool,
    /// How many words of its name were not.
    pub left: u32,
    /// The words only described the kind of place, as in "cafe".
    pub kind_only: bool,
    pub typo: bool,
}
impl Places {
    pub fn open(p: &Path) -> Result<Self> {
        let s = Sections::open(p)?;
        let vocab = s.strs("vocab")?;
        Ok(Self {
            spots: s.get("spots")?,
            addr: s.get("addr")?,
            addr_from: s.get("addr_from")?,
            from: s.get("from")?,
            addrs: s.strs("addrs")?,
            sources: s.strs("sources")?,
            rows: s.get("rows")?,
            post: s.get("post")?,
            post_at: s.get("post_at")?,
            names: s.strs("names")?,
            subs: s.strs("subs")?,
            kinds: s.strs("kinds")?,
            vocab,
            typos: Typos::new(s.get("vt_top")?, s.get("vt_k")?, vocab),
            ac: s.strs("ac")?,
            ac_ref: s.get("ac_ref")?,
            ac_rank: s.get("ac_rank")?,
            meta: s.strs("meta")?,
            by_osm: Default::default(),
        })
    }
    /// The street address of a place, and who says so.
    pub fn street_address(&self, i: u32) -> Option<(&'static str, &'static str)> {
        let a = self.addr[i as usize];
        (a > 0).then(|| (self.addrs.get(a), self.sources.get(self.addr_from[i as usize] as u32)))
    }
    pub fn by_osm(&self, osm: u64) -> Option<u32> {
        let v = self.by_osm.get_or_init(|| {
            let mut v: Vec<u32> = (0..self.spots.len() as u32).collect();
            v.sort_unstable_by_key(|i| self.spots[*i as usize].osm);
            v
        });
        v.binary_search_by_key(&osm, |i| self.spots[*i as usize].osm).ok().map(|k| v[k])
    }
    pub fn source(&self, i: u32) -> &'static str {
        self.sources.get(self.from[i as usize] as u32)
    }
    /// Reads the parts every search touches.
    pub fn warm(&self) {
        let t = |b: &[u8]| b.iter().step_by(4096).for_each(|b| _ = std::hint::black_box(*b));
        t(bytemuck::cast_slice(self.spots));
        t(bytemuck::cast_slice(self.rows));
        t(bytemuck::cast_slice(self.post));
        t(bytemuck::cast_slice(self.ac_ref));
        t(bytemuck::cast_slice(self.ac_rank));
    }
    fn list(&self, w: u32) -> &'static [u32] {
        &self.post[self.post_at[w as usize] as usize..self.post_at[w as usize + 1] as usize]
    }
    /// Whether any place uses this word, spelt exactly so.
    pub fn knows(&self, w: &str) -> bool {
        self.vocab.find(w).is_some_and(|i| !self.list(i).is_empty())
    }
    /// Places whose name or kind has every one of these words, best first within each spelling.
    pub fn fits(&self, w: &[String], keep: impl Fn(&Spot) -> bool) -> Vec<Fit> {
        let mut near = vec![];
        // Each word as typed, or failing that as the known words one edit away.
        let mut opts: Vec<Vec<(u32, bool)>> = vec![];
        for x in w {
            let mut v: Vec<(u32, bool)> = self.vocab.find(x).into_iter().map(|i| (i, false)).collect();
            if x.len() >= 4 && v.first().is_none_or(|i| self.list(i.0).len() < 8) {
                self.typos.near(x, &mut near);
                v.extend(near.iter().map(|i| (*i, true)));
            }
            if v.is_empty() {
                return vec![];
            }
            opts.push(v);
        }
        opts.sort_by_key(|v| v.iter().map(|i| self.list(i.0).len()).sum::<usize>());
        opts.dedup();
        let Some((lead, rest)) = opts.split_first() else { return vec![] };
        let mut best: FxHashMap<u32, Fit> = FxHashMap::default();
        for (word, typo) in lead {
            'row: for p in self.list(*word) {
                let r = p >> 1;
                let row = self.rows[r as usize];
                let spot = &self.spots[row.spot as usize];
                if !keep(spot) {
                    continue;
                }
                let (mut named, mut pen) = (1 - (p & 1), if *typo { 5.0 } else { 0.0 });
                let mut slips = *typo;
                for o in rest {
                    let mut hit = None;
                    for (i, t) in o {
                        let l = self.list(*i);
                        let k = l.partition_point(|x| x >> 1 < r);
                        if let Some(x) = l.get(k).filter(|x| *x >> 1 == r) {
                            hit = Some((1 - (x & 1), *t));
                            break;
                        }
                    }
                    let Some((n, t)) = hit else { continue 'row };
                    named += n;
                    slips |= t;
                    pen += if t { 5.0 } else { 0.0 };
                }
                let left = (row.words as u32).saturating_sub(named);
                pen += if named == 0 { 1.0 } else { (left as f32 * 2.0).min(9.0) };
                pen += (opts.len() as u32 - named.min(opts.len() as u32)) as f32 * 0.3 + (row.alt > 0) as u8 as f32 * 0.4;
                let f = Fit { spot: row.spot, pen, whole: left == 0, left, kind_only: named == 0, typo: slips };
                let b = best.entry(row.spot).or_insert(f);
                if f.pen < b.pen {
                    *b = f;
                }
            }
        }
        let mut v: Vec<Fit> = best.into_values().collect();
        v.sort_by(|a, b| a.pen.total_cmp(&b.pen).then(a.spot.cmp(&b.spot)));
        v
    }
    /// Whole words that start with this one, the most used first. None if it is a word already.
    pub fn complete(&self, w: &str) -> Vec<&'static str> {
        let w = words(w).join("");
        if w.is_empty() || self.knows(&w) {
            return vec![];
        }
        let mut i = self.vocab.lower(&w);
        let mut v = vec![];
        while i < self.vocab.len() && self.vocab.get(i as u32).starts_with(&w) {
            v.push((self.list(i as u32).len(), self.vocab.get(i as u32)));
            i += 1;
        }
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().take(4).map(|x| x.1).collect()
    }
    /// Places whose name starts with this text, best known first.
    pub fn starts(&self, q: &str, limit: usize) -> Vec<(u32, u32)> {
        let find = |after: bool| {
            let (mut a, mut b) = (0, self.ac.len());
            while a < b {
                let m = (a + b) / 2;
                let s = self.ac.get(m as u32);
                if s < q || after && s.starts_with(q) { a = m + 1 } else { b = m }
            }
            a
        };
        let (a, b) = (find(false), find(true));
        let mut top: Vec<(u32, u32)> = vec![];
        // A full pass is quick even for one letter: ranks are a flat array.
        for i in a..b {
            let x = (self.ac_rank[i], self.ac_ref[i]);
            if top.len() < limit || x.0 > top.last().unwrap().0 {
                if top.iter().any(|t| t.1 == x.1) {
                    continue;
                }
                let k = top.partition_point(|t| t.0 >= x.0);
                top.insert(k, x);
                top.truncate(limit);
            }
        }
        top
    }
}
