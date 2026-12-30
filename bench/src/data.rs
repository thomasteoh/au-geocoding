//! Flat benchmark dataset: distinct streets, and addresses clustered by street then number.
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use rustc_hash::FxHashMap;
use std::{fs, io::Write, path::Path};

#[derive(Default)]
pub struct Data {
    pub names: Vec<String>, // distinct street names, sorted
    pub locs: Vec<String>,  // distinct "LOCALITY|STATE", sorted
    pub types: Vec<String>,
    pub st_name: Vec<u32>,
    pub st_type: Vec<u32>,
    pub st_loc: Vec<u32>,
    pub st_pc: Vec<u32>,
    pub st_off: Vec<u32>, // len streets+1
    pub num: Vec<u32>,
    pub flat: Vec<u32>,
    pub lat: Vec<i32>,
    pub lon: Vec<i32>,
}

fn bytes<T>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}
fn col<T: Copy>(dir: &Path, n: &str) -> Result<Vec<T>> {
    let b = fs::read(dir.join(n))?;
    let len = b.len() / size_of::<T>();
    let mut v = Vec::with_capacity(len);
    unsafe {
        std::ptr::copy_nonoverlapping(b.as_ptr(), v.as_mut_ptr() as *mut u8, b.len());
        v.set_len(len);
    }
    Ok(v)
}
fn txt(v: ValueRef) -> String {
    match v {
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => (f as i64).to_string(),
        _ => String::new(),
    }
}
fn lead(s: &str) -> u32 {
    s.bytes()
        .skip_while(|b| !b.is_ascii_digit())
        .take_while(|b| b.is_ascii_digit())
        .fold(0u32, |a, b| a.saturating_mul(10).saturating_add((b - b'0') as u32))
}
fn intern(m: &mut FxHashMap<String, u32>, s: String) -> u32 {
    let n = m.len() as u32;
    *m.entry(s).or_insert(n)
}
fn sorted(m: FxHashMap<String, u32>) -> (Vec<String>, Vec<u32>) {
    let mut v: Vec<(String, u32)> = m.into_iter().collect();
    v.sort();
    let mut remap = vec![0; v.len()];
    for (i, (_, o)) in v.iter().enumerate() {
        remap[*o as usize] = i as u32;
    }
    (v.into_iter().map(|x| x.0).collect(), remap)
}

pub fn extract(db: &str, dir: &Path) -> Result<()> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    let (mut n, mut l, mut t) = (FxHashMap::default(), FxHashMap::default(), FxHashMap::default());
    let mut rows: Vec<([u32; 4], u32, u32, i32, i32)> = Vec::with_capacity(16_000_000);
    let mut q = c.prepare("SELECT street_name,street_type,locality_name,state,postcode,street_number,flat_number,latitude,longitude FROM address WHERE latitude IS NOT NULL")?;
    let mut r = q.query([])?;
    while let Some(x) = r.next()? {
        let name = txt(x.get_ref(0)?);
        if name.is_empty() {
            continue;
        }
        let k = [
            intern(&mut n, name),
            intern(&mut t, txt(x.get_ref(1)?)),
            intern(&mut l, format!("{}|{}", txt(x.get_ref(2)?), txt(x.get_ref(3)?))),
            lead(&txt(x.get_ref(4)?)),
        ];
        rows.push((
            k,
            lead(&txt(x.get_ref(5)?)),
            lead(&txt(x.get_ref(6)?)),
            (x.get::<_, f64>(7)? * 1e7) as i32,
            (x.get::<_, f64>(8)? * 1e7) as i32,
        ));
    }
    let (names, rn) = sorted(n);
    let (types, rt) = sorted(t);
    let (locs, rl) = sorted(l);
    for r in rows.iter_mut() {
        r.0 = [rn[r.0[0] as usize], rt[r.0[1] as usize], rl[r.0[2] as usize], r.0[3]];
    }
    // Cluster by locality then street, so one suburb's streets sit together.
    rows.sort_unstable_by_key(|r| (r.0[2], r.0[0], r.0[1], r.0[3], r.1, r.2));
    let mut d = Data { names, locs, types, ..Default::default() };
    let mut last = None;
    for r in &rows {
        if last != Some(r.0) {
            last = Some(r.0);
            d.st_name.push(r.0[0]);
            d.st_type.push(r.0[1]);
            d.st_loc.push(r.0[2]);
            d.st_pc.push(r.0[3]);
            d.st_off.push(d.num.len() as u32);
        }
        d.num.push(r.1);
        d.flat.push(r.2);
        d.lat.push(r.3);
        d.lon.push(r.4);
    }
    d.st_off.push(d.num.len() as u32);
    fs::create_dir_all(dir)?;
    let w = |n: &str, b: &[u8]| -> Result<()> {
        fs::File::create(dir.join(n))?.write_all(b)?;
        Ok(())
    };
    w("names", d.names.join("\n").as_bytes())?;
    w("locs", d.locs.join("\n").as_bytes())?;
    w("types", d.types.join("\n").as_bytes())?;
    w("st_name", bytes(&d.st_name))?;
    w("st_type", bytes(&d.st_type))?;
    w("st_loc", bytes(&d.st_loc))?;
    w("st_pc", bytes(&d.st_pc))?;
    w("st_off", bytes(&d.st_off))?;
    w("num", bytes(&d.num))?;
    w("flat", bytes(&d.flat))?;
    w("lat", bytes(&d.lat))?;
    w("lon", bytes(&d.lon))?;
    println!(
        "names {} types {} localities {} streets {} addresses {}",
        d.names.len(),
        d.types.len(),
        d.locs.len(),
        d.st_name.len(),
        d.num.len()
    );
    Ok(())
}

pub fn load(dir: &Path) -> Result<Data> {
    let s = |n: &str| -> Result<Vec<String>> { Ok(fs::read_to_string(dir.join(n))?.split('\n').map(String::from).collect()) };
    Ok(Data {
        names: s("names")?,
        locs: s("locs")?,
        types: s("types")?,
        st_name: col(dir, "st_name")?,
        st_type: col(dir, "st_type")?,
        st_loc: col(dir, "st_loc")?,
        st_pc: col(dir, "st_pc")?,
        st_off: col(dir, "st_off")?,
        num: col(dir, "num")?,
        flat: col(dir, "flat")?,
        lat: col(dir, "lat")?,
        lon: col(dir, "lon")?,
    })
}
