//! The data file: named sections of plain arrays, mapped into memory and used in place.
use anyhow::{Context, Result, bail};
use bytemuck::{Pod, Zeroable};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufWriter, Seek, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"GEOAU001";

/// One address. Rows are grouped by street and sorted by number, so a street's houses sit together.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Addr {
    pub num: u32,
    pub last: u32,
    pub flat: u32,
    pub lat: i32,
    pub lon: i32,
    pub pid: u32, // nine digits of the G-NAF id
    pub ext: u32, // index into `ext`: number and unit letters, lot, building
    pub level: u16,
    pub pc: u16,
    pub ftype: u8,
    pub ltype: u8,
    pub geo: u8,   // G-NAF geocode type, index into GEO
    pub flags: u8, // low 4 bits: pid prefix; then ALIAS, UNIT; top 2: confidence + 1
}
pub const ALIAS: u8 = 16;
pub const UNIT: u8 = 32;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Street {
    pub loc: u32,
    pub name: u32,
    pub disp: u32,
    pub first: u32,
    pub lat: i32,
    pub lon: i32,
    pub typ: u16,
    pub pc: u16,
    pub suffix: u8,
    pub pad: [u8; 3],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Loc {
    pub name: u32,
    pub count: u32,
    pub first: u32,
    pub lat: i32,
    pub lon: i32,
    pub s: i32,
    pub w: i32,
    pub n: i32,
    pub e: i32,
    pub pc: u16,
    pub state: u8,
    pub pad: u8,
}
/// A name a street goes by in a suburb. Official names and aliases both have one.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub loc: u32,
    pub name: u32,
    pub street: u32,
    pub typ: u16,
    pub suffix: u8,
    pub alias: u8,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocKey {
    pub name: u32,
    pub loc: u32,
    pub alias: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct Point {
    pub lat: i32,
    pub lon: i32,
    pub addr: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default)]
pub struct PcLoc {
    pub loc: u32,
    pub count: u32,
    pub lat: i32,
    pub lon: i32,
    pub pc: u16,
    pub pad: u16,
}

/// One version of an address whose id changed when it was renamed or renumbered. Versions of one address share
/// a group and sit together, oldest first.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub group: u32,
    pub from: u32, // yyyymmdd
    pub to: u32,   // 0 for the latest version
    pub addr: u32,
    pub what: u32, // bits, one for each entry of CHANGED
}
/// What can differ from the version before: G-NAF's code, and the name callers see.
pub const CHANGED: &[(&str, &str)] = &[
    ("LOC", "suburb"),
    ("STN", "street"),
    ("STT", "street_type"),
    ("STS", "street_suffix"),
    ("NOF", "number"),
    ("NOL", "last_number"),
    ("LOT", "lot"),
    ("LVN", "level"),
    ("PPC", "postcode"),
];

/// G-NAF geocode type, and what it means for the caller.
pub const GEO: &[(&str, &str)] = &[
    ("", "unknown"),
    ("BC", "building"),
    ("BCM", "building"),
    ("BAP", "building"),
    ("FDA", "building"),
    ("UC", "building"),
    ("UCM", "building"),
    ("EA", "building"),
    ("EAS", "building"),
    ("PC", "property"),
    ("PCM", "property"),
    ("PAPS", "property"),
    ("FCS", "property"),
    ("PAP", "frontage"),
    ("FC", "frontage"),
    ("DF", "frontage"),
    ("LB", "frontage"),
    ("CDF", "frontage"),
    ("GG", "estimated"),
    ("STL", "street"),
    ("LOC", "suburb"),
];

pub struct Writer {
    f: BufWriter<File>,
    dir: Vec<(String, u64, u64)>,
}
impl Writer {
    pub fn new(p: &Path) -> Result<Self> {
        let mut f = BufWriter::with_capacity(1 << 20, File::create(p)?);
        f.write_all(&[0u8; 4096])?;
        Ok(Self { f, dir: vec![] })
    }
    pub fn put<T: Pod>(&mut self, name: &str, v: &[T]) -> Result<()> {
        let at = self.f.stream_position()?;
        let b: &[u8] = bytemuck::cast_slice(v);
        self.f.write_all(b)?;
        self.f.write_all(&vec![0u8; (64 - b.len() % 64) % 64])?;
        self.dir.push((name.into(), at, b.len() as u64));
        Ok(())
    }
    pub fn strs(&mut self, name: &str, v: &[String]) -> Result<()> {
        let mut o = Vec::with_capacity(v.len() + 1);
        let mut t = Vec::new();
        for s in v {
            o.push(u32::try_from(t.len())?);
            t.extend_from_slice(s.as_bytes());
        }
        o.push(u32::try_from(t.len())?);
        self.put(&format!("{name}.o"), &o)?;
        self.put(&format!("{name}.t"), &t)
    }
    pub fn finish(mut self) -> Result<()> {
        let mut h = MAGIC.to_vec();
        h.extend((self.dir.len() as u64).to_le_bytes());
        for (n, a, l) in &self.dir {
            let mut b = [0u8; 16];
            b[..n.len()].copy_from_slice(n.as_bytes());
            h.extend(b);
            h.extend(a.to_le_bytes());
            h.extend(l.to_le_bytes());
        }
        if h.len() > 4096 {
            bail!("too many sections");
        }
        self.f.rewind()?;
        self.f.write_all(&h)?;
        self.f.flush()?;
        self.f.get_ref().sync_all()?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct Strs {
    o: &'static [u32],
    t: &'static [u8],
}
impl Strs {
    pub fn len(&self) -> usize {
        self.o.len() - 1
    }
    pub fn get(&self, i: u32) -> &'static str {
        let i = i as usize;
        unsafe { std::str::from_utf8_unchecked(&self.t[self.o[i] as usize..self.o[i + 1] as usize]) }
    }
    /// Where s is, or would be, in a sorted table.
    pub fn lower(&self, s: &str) -> usize {
        let (mut a, mut b) = (0, self.len());
        while a < b {
            let m = (a + b) / 2;
            if self.get(m as u32) < s { a = m + 1 } else { b = m }
        }
        a
    }
    /// Index of s in a sorted table.
    pub fn find(&self, s: &str) -> Option<u32> {
        let (mut a, mut b) = (0, self.len());
        while a < b {
            let m = (a + b) / 2;
            match self.get(m as u32).cmp(s) {
                std::cmp::Ordering::Less => a = m + 1,
                std::cmp::Ordering::Greater => b = m,
                _ => return Some(m as u32),
            }
        }
        None
    }
}
/// Typo index over a string table: sorted (hash of a one-letter deletion, string).
#[derive(Clone, Copy)]
pub struct Typos {
    top: &'static [u32],
    k: &'static [[u32; 2]],
    s: Strs,
}
impl Typos {
    pub fn new(top: &'static [u32], k: &'static [[u32; 2]], s: Strs) -> Self {
        Self { top, k, s }
    }
    /// Every string within one edit of w, except w itself.
    pub fn near(&self, w: &str, out: &mut Vec<u32>) {
        out.clear();
        let mut d = Vec::with_capacity(w.len() + 1);
        crate::text::deletions(w.as_bytes(), &mut d);
        for h in d {
            let t = (h >> 16) as usize;
            let e = self.top[t + 1] as usize;
            let mut i = self.top[t] as usize;
            i += self.k[i..e].partition_point(|x| x[0] < h);
            while i < e && self.k[i][0] == h {
                let id = self.k[i][1];
                if !out.contains(&id) && crate::text::edits(w.as_bytes(), self.s.get(id).as_bytes(), 1) == 1 {
                    out.push(id);
                }
                i += 1;
            }
        }
    }
}
pub fn typo_index(v: &[String]) -> (Vec<u32>, Vec<[u32; 2]>) {
    let mut k = Vec::new();
    let mut d = Vec::new();
    for (i, s) in v.iter().enumerate() {
        crate::text::deletions(s.as_bytes(), &mut d);
        k.extend(d.iter().map(|h| [*h, i as u32]));
    }
    k.sort_unstable();
    let mut top = vec![0u32; 65537];
    for x in &k {
        top[(x[0] >> 16) as usize + 1] += 1;
    }
    for i in 1..top.len() {
        top[i] += top[i - 1];
    }
    (top, k)
}

/// A mapped file and where each named section of it is.
pub struct Sections(HashMap<String, &'static [u8]>);
impl Sections {
    pub fn open(p: &Path) -> Result<Self> {
        let f = File::open(p).with_context(|| format!("opening {}", p.display()))?;
        let m: &'static memmap2::Mmap = Box::leak(Box::new(unsafe { memmap2::Mmap::map(&f)? }));
        if m.len() < 4096 || &m[..8] != MAGIC {
            bail!("{} is not a geoau data file, or the build was interrupted", p.display());
        }
        let u = |o: usize| u64::from_le_bytes(m[o..o + 8].try_into().unwrap()) as usize;
        let mut s: HashMap<String, &'static [u8]> = HashMap::new();
        for i in 0..u(8) {
            let o = 16 + i * 32;
            let n = String::from_utf8_lossy(&m[o..o + 16]).trim_end_matches('\0').to_string();
            s.insert(n, m.get(u(o + 16)..u(o + 16) + u(o + 24)).context("data file is cut short")?);
        }
        Ok(Self(s))
    }
    pub fn get<T: Pod>(&self, n: &str) -> Result<&'static [T]> {
        Ok(bytemuck::cast_slice(self.0.get(n).copied().with_context(|| format!("section {n} missing"))?))
    }
    pub fn strs(&self, n: &str) -> Result<Strs> {
        Ok(Strs { o: self.get(&format!("{n}.o"))?, t: self.get(&format!("{n}.t"))? })
    }
}
pub struct Data {
    pub addrs: &'static [Addr],
    pub streets: &'static [Street],
    pub locs: &'static [Loc],
    pub keys: &'static [Key],
    pub key_at: &'static [u32], // keys of suburb l: key_at[l]..key_at[l+1]
    pub by_name: &'static [u32],
    pub name_at: &'static [u32], // key indexes for street name n
    pub loc_keys: &'static [LocKey],
    pub pcs: &'static [PcLoc],
    pub names: Strs,
    pub loc_names: Strs,
    pub disp: Strs,
    pub loc_disp: Strs,
    pub types: Strs,
    pub type_abbr: Strs,
    pub suffixes: Strs,
    pub ftypes: Strs,
    pub ltypes: Strs,
    pub ext: Strs,
    pub parcel: Strs,
    pub meta: Strs,
    pub name_typos: Typos,
    pub loc_typos: Typos,
    pub points: &'static [Point],
    pub by_pid: &'static [u32],
    pub alias_of: &'static [[u32; 2]],
    pub links: &'static [Link],
    pub link_of: &'static [[u32; 2]], // address, its place in links
    pub ac: Strs,
    pub ac_ref: &'static [u32],
    pub ac_max: &'static [u32],
}
impl Data {
    pub fn open(p: &Path) -> Result<Self> {
        let s = Sections::open(p)?;
        let st = |n: &str| s.strs(n);
        let (names, loc_names) = (st("names")?, st("loc_names")?);
        let d = Self {
            addrs: s.get("addrs")?,
            streets: s.get("streets")?,
            locs: s.get("locs")?,
            keys: s.get("keys")?,
            key_at: s.get("key_at")?,
            by_name: s.get("by_name")?,
            name_at: s.get("name_at")?,
            loc_keys: s.get("loc_keys")?,
            pcs: s.get("pcs")?,
            names,
            loc_names,
            disp: st("disp")?,
            loc_disp: st("loc_disp")?,
            types: st("types")?,
            type_abbr: st("type_abbr")?,
            suffixes: st("suffixes")?,
            ftypes: st("ftypes")?,
            ltypes: st("ltypes")?,
            ext: st("ext")?,
            parcel: st("parcel")?,
            meta: st("meta")?,
            name_typos: Typos { top: s.get("nt_top")?, k: s.get("nt_k")?, s: names },
            loc_typos: Typos { top: s.get("lt_top")?, k: s.get("lt_k")?, s: loc_names },
            points: s.get("points")?,
            by_pid: s.get("by_pid")?,
            alias_of: s.get("alias_of")?,
            links: s.get("links")?,
            link_of: s.get("link_of")?,
            ac: st("ac")?,
            ac_ref: s.get("ac_ref")?,
            ac_max: s.get("ac_max")?,
        };
        Ok(d)
    }
    /// Reads the parts every search touches, so the first queries are as fast as the rest.
    pub fn warm(&self) -> u64 {
        fn t<T: Pod>(v: &[T]) -> u64 {
            bytemuck::cast_slice::<T, u8>(v).iter().step_by(4096).map(|b| std::hint::black_box(*b) as u64).sum()
        }
        t(self.streets)
            + t(self.locs)
            + t(self.keys)
            + t(self.by_name)
            + t(self.names.t)
            + t(self.names.o)
            + t(self.name_typos.k)
            + t(self.loc_typos.k)
            + t(self.ac.t)
            + t(self.ac.o)
            + t(self.ac_max)
            + t(self.addrs)
            + t(self.points)
            + t(self.by_pid)
    }
    pub fn houses(&self, s: u32) -> &'static [Addr] {
        &self.addrs[self.streets[s as usize].first as usize..self.streets[s as usize + 1].first as usize]
    }
    pub fn street_of(&self, a: u32) -> u32 {
        self.streets.partition_point(|s| s.first <= a) as u32 - 1
    }
    pub fn loc_streets(&self, l: u32) -> &'static [Key] {
        &self.keys[self.key_at[l as usize] as usize..self.key_at[l as usize + 1] as usize]
    }
}

impl Addr {
    /// No data supplier lists this address any more. G-NAF calls it retired and keeps the record.
    pub fn retired(&self) -> bool {
        self.flags >> 6 == 0
    }
}
