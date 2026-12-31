//! Reads a G-NAF release as it is published: a zip of pipe-separated files, or the folder it unpacks to.
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

/// Tables every state must have. One left out would look like missing data, not like an error.
const TABLES: [&str; 11] = [
    "STATE",
    "LOCALITY",
    "LOCALITY_ALIAS",
    "LOCALITY_POINT",
    "STREET_LOCALITY",
    "STREET_LOCALITY_ALIAS",
    "STREET_LOCALITY_POINT",
    "ADDRESS_DETAIL",
    "ADDRESS_ALIAS",
    "ADDRESS_DEFAULT_GEOCODE",
    "ADDRESS_FEATURE",
];

pub struct Release {
    path: PathBuf,
    zip: bool,
    /// (table, state) to the file's path, or its name in the zip. The state is empty for the code lists.
    files: BTreeMap<(String, String), String>,
}
/// "VIC_ADDRESS_DETAIL_psv.psv" is ADDRESS_DETAIL for VIC, and "Authority_Code_STREET_TYPE_AUT_psv.psv" is STREET_TYPE_AUT.
fn table_of(path: &str) -> Option<(String, String)> {
    let n = path.rsplit(['/', '\\']).next()?.strip_suffix("_psv.psv")?;
    if let Some(t) = n.strip_prefix("Authority_Code_") {
        return Some((t.into(), String::new()));
    }
    let (s, t) = n.split_once('_')?;
    Some((t.into(), s.into()))
}
fn walk(d: &Path, depth: u8, o: &mut Vec<String>) -> Result<()> {
    for f in std::fs::read_dir(d).with_context(|| format!("reading {}", d.display()))? {
        let f = f?.path();
        if f.is_dir() && depth > 0 {
            walk(&f, depth - 1, o)?;
        } else if f.is_file() {
            o.push(f.to_str().context("a file name is not UTF-8")?.into());
        }
    }
    Ok(())
}
impl Release {
    pub fn open(path: &Path) -> Result<Self> {
        let zip = path.is_file();
        let mut names = vec![];
        if zip {
            let z = zip::ZipArchive::new(File::open(path)?).with_context(|| format!("{} is not a whole zip file", path.display()))?;
            for n in z.file_names() {
                names.push(n?.to_string());
            }
        } else {
            walk(path, 5, &mut names)?;
        }
        let mut files = BTreeMap::new();
        for n in names {
            if let Some(k) = table_of(&n)
                && let Some(old) = files.insert(k, n.clone())
            {
                bail!("{old} and {n} are the same table; give one release at a time");
            }
        }
        let r = Self { path: path.into(), zip, files };
        let states = r.states("ADDRESS_DETAIL");
        ensure!(!states.is_empty(), "no G-NAF files in {}", path.display());
        for t in TABLES {
            let gap: Vec<_> = states.difference(&r.states(t)).cloned().collect();
            ensure!(gap.is_empty(), "{t} is missing for {}", gap.join(", "));
        }
        Ok(r)
    }
    fn states(&self, table: &str) -> BTreeSet<String> {
        self.files.keys().filter(|k| k.0 == table).map(|k| k.1.clone()).collect()
    }
    /// The name in its folders, such as "G-NAF NOVEMBER 2026", written the way users see it.
    pub fn name(&self) -> Option<String> {
        self.files.values().next()?.split(['/', '\\']).find_map(|p| {
            let m = p.to_uppercase().strip_prefix("G-NAF ")?.to_string();
            let (m, y) = m.trim().split_once(' ')?;
            let n = format!("G-NAF {}{} {y}", m.get(..1)?, m.get(1..)?.to_lowercase());
            crate::build::release_id(&n).map(|_| n)
        })
    }
    fn read(&self, file: &str, f: &mut dyn FnMut(&mut dyn BufRead) -> Result<()>) -> Result<()> {
        if self.zip {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(&self.path)?))?;
            f(&mut BufReader::with_capacity(1 << 20, z.by_name(file)?))
        } else {
            f(&mut BufReader::with_capacity(1 << 20, File::open(file)?))
        }
    }
    /// Every row of a table, state by state, with the columns asked for. Columns are found by the names in the first line.
    pub fn each(&self, table: &str, cols: &[&str], mut f: impl FnMut(&[&str]) -> Result<()>) -> Result<()> {
        let mut seen = false;
        for ((_, _), file) in self.files.iter().filter(|x| x.0.0 == table) {
            seen = true;
            self.read(file, &mut |r| rows(r, cols, &mut f)).with_context(|| format!("reading {file}"))?;
        }
        ensure!(seen, "the release has no {table}");
        Ok(())
    }
}
fn rows(r: &mut dyn BufRead, cols: &[&str], f: &mut dyn FnMut(&[&str]) -> Result<()>) -> Result<()> {
    let mut head = String::new();
    r.read_line(&mut head)?;
    let names: Vec<&str> = head.trim_start_matches('\u{feff}').trim_end().split('|').collect();
    let at = cols
        .iter()
        .map(|c| names.iter().position(|n| n.eq_ignore_ascii_case(c)).with_context(|| format!("no column {c}")))
        .collect::<Result<Vec<_>>>()?;
    let mut line = vec![];
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let l = String::from_utf8_lossy(&line);
        let l = l.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            continue;
        }
        let v: Vec<&str> = l.split('|').collect();
        ensure!(v.len() == names.len(), "expected {} columns: {l}", names.len());
        let mut o = [""; 32];
        for (x, i) in o.iter_mut().zip(&at) {
            *x = v[*i].trim();
        }
        f(&o[..at.len()])?;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_names() {
        let is = |p: &str, t: &str, s: &str| assert_eq!(table_of(p), Some((t.into(), s.into())));
        is("G-NAF/G-NAF NOVEMBER 2026/Standard/VIC_STREET_LOCALITY_POINT_psv.psv", "STREET_LOCALITY_POINT", "VIC");
        is("a\\Authority_Code_STREET_TYPE_AUT_psv.psv", "STREET_TYPE_AUT", "");
        assert_eq!(table_of("Counts.csv"), None);
    }
    #[test]
    fn reads_columns_by_name() {
        let mut got = vec![];
        let t = "A|B|C\r\n1| x |3\r\n\r\n4|y|\r\n";
        rows(&mut t.as_bytes(), &["c", "B"], &mut |r| {
            got.push(r.join(","));
            Ok(())
        })
        .unwrap();
        assert_eq!(got, ["3,x", ",y"]);
        assert!(rows(&mut t.as_bytes(), &["D"], &mut |_| Ok(())).is_err());
        assert!(rows(&mut "A|B\n1\n".as_bytes(), &["A"], &mut |_| Ok(())).is_err());
    }
    /// A made-up release: two streets in one suburb. Only the columns geoau reads.
    const MADE_UP: &str = "\
Authority_Code_STREET_TYPE_AUT|CODE|NAME;STREET|ST;ROAD|RD
Authority_Code_STREET_SUFFIX_AUT|CODE|NAME;N|NORTH
Authority_Code_FLAT_TYPE_AUT|CODE|NAME;UNIT|UNIT
Authority_Code_LEVEL_TYPE_AUT|CODE|NAME;L|LEVEL
VIC_STATE|STATE_PID|STATE_ABBREVIATION;2|VIC
VIC_LOCALITY|LOCALITY_PID|LOCALITY_NAME|STATE_PID|PRIMARY_POSTCODE|LOCALITY_CLASS_CODE;L1|WOMBAT GULLY|2|3999|G
VIC_LOCALITY_POINT|LOCALITY_PID|DATE_RETIRED|LONGITUDE|LATITUDE;L1||145.2|-37.2
VIC_LOCALITY_ALIAS|LOCALITY_PID|NAME;L1|WOMBAT CREEK
VIC_STREET_LOCALITY|STREET_LOCALITY_PID|STREET_NAME|STREET_TYPE_CODE|STREET_SUFFIX_CODE|LOCALITY_PID|STREET_CLASS_CODE;S1|BANKSIA|STREET||L1|C;S2|QUOLL|ROAD|N|L1|C
VIC_STREET_LOCALITY_POINT|STREET_LOCALITY_PID|DATE_RETIRED|LONGITUDE|LATITUDE;S2||145.3|-37.3
VIC_STREET_LOCALITY_ALIAS|STREET_LOCALITY_PID|STREET_NAME|STREET_TYPE_CODE|STREET_SUFFIX_CODE
VIC_ADDRESS_DEFAULT_GEOCODE|ADDRESS_DETAIL_PID|LATITUDE|LONGITUDE|GEOCODE_TYPE_CODE;GAVIC900000001|-37.21|145.21|FCS;GAVIC900000002|-37.22|145.22|FCS;GAVIC900000003|-37.23|145.23|FCS
VIC_ADDRESS_ALIAS|ALIAS_PID|PRINCIPAL_PID
VIC_ADDRESS_FEATURE|ADDRESS_FEATURE_PID|ADDRESS_DETAIL_PID|DATE_ADDRESS_DETAIL_CREATED|DATE_ADDRESS_DETAIL_RETIRED|ADDRESS_CHANGE_TYPE_CODE";
    const DETAIL: &str = "ADDRESS_DETAIL_PID|STREET_LOCALITY_PID|NUMBER_FIRST|FLAT_TYPE_CODE|FLAT_NUMBER|POSTCODE|CONFIDENCE|ALIAS_PRINCIPAL|DATE_RETIRED|\
NUMBER_FIRST_PREFIX|NUMBER_FIRST_SUFFIX|NUMBER_LAST|NUMBER_LAST_SUFFIX|FLAT_NUMBER_PREFIX|FLAT_NUMBER_SUFFIX|LEVEL_TYPE_CODE|LEVEL_NUMBER_PREFIX|LEVEL_NUMBER|\
LEVEL_NUMBER_SUFFIX|LOT_NUMBER_PREFIX|LOT_NUMBER|LOT_NUMBER_SUFFIX|BUILDING_NAME|PRIMARY_SECONDARY|LEGAL_PARCEL_ID";
    fn made_up() -> Vec<(String, String)> {
        let mut v: Vec<_> = MADE_UP
            .lines()
            .map(|l| {
                let (n, t) = l.split_once('|').unwrap();
                (n.to_string(), t.replace(';', "\r\n") + "\r\n")
            })
            .collect();
        let mut d = format!("{DETAIL}\r\n");
        for x in ["1|S1|7|||3999|2|P|", "2|S1|7|UNIT|3|3999|2|P|", "3|S1|9|||3999|2|P|2030-01-01"] {
            d += &format!("GAVIC90000000{x}{}\r\n", "|".repeat(16));
        }
        v.push(("VIC_ADDRESS_DETAIL".into(), d));
        v
    }
    #[test]
    fn builds_from_a_folder_or_a_zip() {
        let dir = std::env::temp_dir().join(format!("geoau-test-{}-gnaf", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inner = dir.join("in/G-NAF/G-NAF MAY 2031/Standard");
        std::fs::create_dir_all(&inner).unwrap();
        let mut z = zip::ZipWriter::new(File::create(dir.join("g.zip")).unwrap());
        for (n, t) in made_up() {
            use std::io::Write;
            std::fs::write(inner.join(format!("{n}_psv.psv")), &t).unwrap();
            z.start_file(format!("G-NAF/G-NAF MAY 2031/Standard/{n}_psv.psv"), zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let mut got = vec![];
        for from in ["in", "g.zip"] {
            let g = Release::open(&dir.join(from)).unwrap();
            assert_eq!(g.name().unwrap(), "G-NAF May 2031");
            let out = dir.join("out.bin");
            crate::build::build(&g, &out, &g.name().unwrap()).unwrap();
            crate::file::verify(&out).unwrap();
            let e = crate::search::Engine::new(crate::file::Data::open(&out).unwrap());
            let a = |q: &str| e.search(q, 1).results.first().map(|r| r.address.clone()).unwrap_or_default();
            assert_eq!(a("unit 3 7 banksia st wombat gully"), "Unit 3, 7 Banksia Street, Wombat Gully VIC 3999");
            assert_eq!(a("quoll road north wombat creek"), "Quoll Road North, Wombat Gully VIC 3999");
            assert_eq!(e.current, 2, "the withdrawn address is left out");
            got.push(std::fs::read(&out).unwrap());
        }
        assert!(got[0] == got[1]);
        // A damaged zip, and a release with a table missing.
        let mut b = std::fs::read(dir.join("g.zip")).unwrap();
        b.truncate(b.len() / 2);
        std::fs::write(dir.join("g.zip"), b).unwrap();
        assert!(Release::open(&dir.join("g.zip")).is_err());
        std::fs::remove_file(inner.join("VIC_ADDRESS_FEATURE_psv.psv")).unwrap();
        assert!(Release::open(&dir.join("in")).err().unwrap().to_string().contains("ADDRESS_FEATURE is missing for VIC"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
