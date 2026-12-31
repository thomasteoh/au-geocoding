//! Fills the data folder and keeps it current: addresses from a G-NAF release, landmarks from OpenStreetMap.
//! Every new file is built beside the current one, checked, and then moved into its place. It is safe to stop
//! this at any point and run it again.
use crate::{build, file, gnaf::Release, history, places, search::Engine, text::norm};
use anyhow::{Context, Result, bail, ensure};
use md5::{Digest, Md5};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const GNAF_PAGE: &str = "https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf";
const MAP: &str = "https://download.geofabrik.de/australia-oceania/australia-latest.osm.pbf";
/// Fewer landmarks than this means that most of the map is missing.
const LEAST: usize = 400_000;
/// Searches that any map of Australia answers, and part of the answer.
const KNOWN: [(&str, &str); 4] = [
    ("Melbourne Central Station", "Melbourne Central Station, Melbourne"),
    ("Sydney Opera House", "Sydney Opera House, Sydney"),
    ("Coles in Tunstall Square", "Coles, Doncaster East"),
    ("Brisbane Airport", "Airport"),
];

/// The data folder's files.
#[derive(Clone)]
pub struct Files {
    pub dir: PathBuf,
    pub data: PathBuf,
    pub places: PathBuf,
    pub db: PathBuf,
    pub history: PathBuf,
}
impl Files {
    pub fn extra(&self) -> PathBuf {
        self.dir.join("enrich.tsv")
    }
    /// The folder of the keys and logs. It is the data folder unless GEOAU_DB says otherwise, so that others can be given the data alone.
    pub fn private(&self) -> &Path {
        self.db.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
    }
    /// Changes from before the first release loaded here. Made once by scripts/past.py and scripts/past-places.sh.
    pub fn past(&self) -> PathBuf {
        self.history.with_file_name("past.db")
    }
    /// Its time is when the map was last checked for news.
    pub fn checked(&self) -> PathBuf {
        self.dir.join("map.checked")
    }
}
#[derive(clap::Args, Default)]
pub struct Sources {
    /// A G-NAF release (GDA2020): the zip, the folder it unpacks to, or a URL. "latest" asks data.gov.au.
    /// Needed only for the first run and for each new release
    #[arg(long)]
    pub gnaf: Option<String>,
    /// An OpenStreetMap extract (.osm.pbf): a file or a URL. The default is Geofabrik's current map of Australia
    #[arg(long, env = "GEOAU_MAP")]
    pub map: Option<String>,
    /// Landmark facts from other open data (enrich.tsv): a file or a URL. Kept and used again on every later run
    #[arg(long)]
    pub extra: Option<String>,
    /// The name of the G-NAF release, when the files don't say
    #[arg(long)]
    pub release: Option<String>,
    /// Accept a state losing more than 2% of its addresses
    #[arg(long)]
    pub force: bool,
    /// The data covers only part of Australia, so skip the checks that expect all of it
    #[arg(long)]
    pub partial: bool,
}

fn web(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("geoau/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .into()
}
/// Runs it up to three times, for faults that pass.
fn retry<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    for wait in [5, 20] {
        match f() {
            Ok(x) => return Ok(x),
            // The server has answered, and asking again won't change that.
            Err(e) if matches!(e.downcast_ref(), Some(ureq::Error::StatusCode(400..=499))) => return Err(e),
            Err(e) => eprintln!("{e:#}; trying again in {wait}s"),
        }
        std::thread::sleep(Duration::from_secs(wait));
    }
    f()
}
fn get_text(url: &str) -> Result<String> {
    retry(|| Ok(agent().get(url).call()?.body_mut().read_to_string()?)).with_context(|| format!("reading {url}"))
}
/// Downloads to `to` and returns its MD5, or None when it is the version already seen, going by its Last-Modified date.
fn download(url: &str, to: &Path, seen: Option<&str>) -> Result<Option<(String, Option<String>)>> {
    retry(|| {
        let mut q = agent().get(url);
        if let Some(s) = seen {
            q = q.header("if-modified-since", s);
        }
        let r = q.call()?;
        if r.status() == 304 {
            return Ok(None);
        }
        let head = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        let (size, date) = (head("content-length").and_then(|v| v.parse::<u64>().ok()), head("last-modified"));
        ensure!(!head("content-type").is_some_and(|t| t.starts_with("text/html")), "the server sent a web page, not a file");
        let mut r = r.into_body().into_reader();
        let mut f = File::create(to).with_context(|| format!("creating {}", to.display()))?;
        let (mut sum, mut b, mut n, mut told) = (Md5::new(), vec![0; 1 << 20], 0u64, Instant::now());
        loop {
            let k = r.read(&mut b)?;
            if k == 0 {
                break;
            }
            f.write_all(&b[..k])?;
            sum.update(&b[..k]);
            n += k as u64;
            if told.elapsed() > Duration::from_secs(15) {
                eprintln!("  {} of {} MB", n / 1_000_000, size.map_or("?".into(), |s| (s / 1_000_000).to_string()));
                told = Instant::now();
            }
        }
        ensure!(size.is_none_or(|s| s == n), "the download stopped at {n} bytes");
        f.sync_all()?;
        Ok(Some((sum.finalize().iter().map(|x| format!("{x:02x}")).collect(), date)))
    })
    .with_context(|| format!("downloading {url}"))
}
/// The newest national GDA2020 zip among the files data.gov.au lists.
fn newest(list: &serde_json::Value) -> Option<String> {
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    list["result"]["resources"]
        .as_array()?
        .iter()
        .filter_map(|r| {
            let u = r["url"].as_str()?;
            let n = u.rsplit('/').next()?.to_lowercase();
            if !(n.ends_with(".zip") && n.contains("allstates") && n.contains("gda2020")) {
                return None;
            }
            // g-naf_nov26_allstates_gda2020_psv_1025.zip
            let d = n.strip_prefix("g-naf_")?;
            let month = m.iter().position(|m| d.starts_with(m))?;
            Some((d.get(3..5)?.parse::<u32>().ok()?, month, u.to_string()))
        })
        .max()
        .map(|x| x.2)
}
fn latest() -> Result<String> {
    let api = "https://data.gov.au/data/api/3/action/package_show?id=geocoded-national-address-file-g-naf";
    get_text(api)
        .and_then(|t| newest(&serde_json::from_str(&t)?).context("no national GDA2020 file is listed"))
        .with_context(|| format!("data.gov.au did not say where the latest G-NAF is. Download the GDA2020 zip from {GNAF_PAGE} in a browser and give it with --gnaf"))
}

/// Moves a new file into place and keeps the one before it.
fn swap(new: &Path, cur: &Path, keep: bool) -> Result<()> {
    if keep && cur.exists() {
        let prev = cur.with_extension(format!("prev.{}", cur.extension().unwrap_or_default().to_string_lossy()));
        let _ = std::fs::remove_file(&prev);
        std::fs::hard_link(cur, &prev).or_else(|_| std::fs::copy(cur, &prev).map(|_| ()))?;
    }
    std::fs::rename(new, cur).with_context(|| format!("replacing {}", cur.display()))
}
fn remove(p: &Path) {
    let _ = std::fs::remove_file(p);
}
/// Removes a file when dropped, so nothing is left behind after a failure.
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

pub fn run(f: &Files, s: &Sources) -> Result<()> {
    std::fs::create_dir_all(&f.dir)?;
    let lock = File::create(f.dir.join(".hydrate.lock")).with_context(|| format!("{} is not writable", f.dir.display()))?;
    if lock.try_lock().is_err() {
        bail!("another run is filling {}", f.dir.display());
    }
    if let Some(x) = &s.extra {
        let new = Temp(f.dir.join("enrich.new.tsv"));
        if web(x) {
            download(x, &new.0, None)?;
        } else {
            std::fs::copy(x, &new.0).with_context(|| format!("copying {x}"))?;
        }
        places::check_extra(&new.0)?;
        swap(&new.0, &f.extra(), true)?;
    }
    let finished = finish(f)?;
    let missing = !f.data.exists();
    let fresh = if s.gnaf.is_some() || missing {
        addresses(f, s)?;
        true
    } else {
        finished
    };
    landmarks(f, s, fresh || s.extra.is_some())?;
    File::create(f.checked())?;
    Ok(())
}
/// Completes a swap that was interrupted. Both files are whole once `hydrate.ready` exists, and it is removed last.
fn finish(f: &Files) -> Result<bool> {
    let ready = f.dir.join("hydrate.ready");
    if !ready.exists() {
        return Ok(false);
    }
    let (data, history) = (f.dir.join("geoau.new.bin"), f.dir.join("history.new.db"));
    if history.exists() {
        std::fs::rename(&history, &f.history)?;
    }
    if data.exists() {
        swap(&data, &f.data, true)?;
    }
    println!("Addresses are now {}", std::fs::read_to_string(&ready)?);
    remove(&ready);
    Ok(true)
}
fn addresses(f: &Files, s: &Sources) -> Result<()> {
    let from = match s.gnaf.as_deref() {
        None | Some("latest") => latest()?,
        Some(x) => x.to_string(),
    };
    ensure!(!from.to_lowercase().contains("gda94"), "{from} is the GDA94 edition, which is 1.8 m out from GPS. Use the GDA2020 one");
    let zip = f.dir.join("gnaf.zip");
    let mut temp = None;
    let path = if web(&from) {
        println!("Downloading {from}");
        temp = Some(Temp(zip.clone()));
        download(&from, &zip, None)?;
        zip
    } else {
        PathBuf::from(&from)
    };
    let g = Release::open(&path)?;
    let name =
        s.release.clone().or_else(|| g.name()).context("the files don't say which release they are; give its name with --release")?;
    let id = build::release_id(&name).context("the release needs a month and year, such as \"G-NAF November 2026\"")?;
    println!("Building {name}");
    let recorded = history::last(&f.history)?;
    // An older layout can't be opened. It can be replaced, but not compared with.
    let old = file::Data::open(&f.data).ok().map(Engine::new);
    let was = old.as_ref().and_then(|e| build::release_id(e.d.meta.get(0)));
    if let (Some(o), Some(w)) = (&old, &was)
        && *w != id
        && (o.d.meta.len() < 3 || o.d.meta.get(2) != build::RULES)
    {
        bail!(
            "the addresses of {w} were built by another version of geoau, so {id} can't be compared with them. Load {w} again first, then {id}"
        );
    }
    if was.is_none()
        && let Some(l) = recorded.as_ref().filter(|l| **l != id)
    {
        bail!(
            "changes are recorded up to {l}, so {id} can't follow without the addresses of {l}. Load {l} first, or move {} away to start a new record",
            f.history.display()
        );
    }
    let (new, hist) = (Temp(f.dir.join("geoau.new.bin")), Temp(f.dir.join("history.new.db")));
    remove(&hist.0);
    build::build(&g, &new.0, &name)?;
    drop(temp);
    file::verify(&new.0)?;
    if let Some(o) = &old
        && was.as_ref() != Some(&id)
    {
        // Work on a copy, so a failure leaves the record alone.
        if f.history.exists() {
            crate::backup::snapshot(&f.history, &hist.0)?;
        }
        history::compare(o, &Engine::new(file::Data::open(&new.0)?), &hist.0, s.force)?;
    }
    let ready = f.dir.join("hydrate.ready");
    std::fs::write(&ready, &name)?;
    File::open(&ready)?.sync_all()?;
    // From here on the new files are kept whatever happens, for the next run to finish with.
    std::mem::forget((new, hist));
    finish(f)?;
    Ok(())
}
fn landmarks(f: &Files, s: &Sources, always: bool) -> Result<()> {
    let from = s.map.as_deref().unwrap_or(MAP);
    // The date of the last map used, as its server gave it.
    let seen = f.dir.join("map.seen");
    let last = std::fs::read_to_string(&seen).ok().filter(|_| !always && f.places.exists());
    let map = f.dir.join("map.osm.pbf");
    let mut temp = None;
    let mut date = None;
    let path = if web(from) {
        println!("Downloading {from}");
        temp = Some(Temp(map.clone()));
        let Some((sum, d)) = download(from, &map, last.as_deref())? else {
            println!("The map has not changed");
            return Ok(());
        };
        date = d;
        if from == MAP {
            let want = get_text(&format!("{from}.md5"))?;
            ensure!(want.split_whitespace().next() == Some(sum.as_str()), "the map does not match its published checksum");
        }
        map
    } else {
        PathBuf::from(from)
    };
    let e = Engine::new(file::Data::open(&f.data)?);
    let new = Temp(f.dir.join("places.new.bin"));
    let extra = Some(f.extra()).filter(|x| x.exists());
    if extra.is_none() {
        println!("No enrich.tsv, so landmarks come from the map alone");
    }
    places::build(&e, &path, extra.as_deref(), &new.0, &places::map_date(&path)?)?;
    drop(temp);
    let p = places::Places::open(&new.0)?;
    let n = p.spots.len();
    if !s.partial {
        ensure!(n >= LEAST, "the new file has only {n} landmarks; at least {LEAST} are expected");
        if let Ok(o) = places::Places::open(&f.places) {
            ensure!(n * 10 > o.spots.len() * 9, "landmarks fall from {} to {n}", o.spots.len());
        }
    }
    let day = p.meta.get(0);
    // A map can be the wrong one or an older one. That must not stop the landmarks being replaced.
    if let Ok(o) = places::Places::open(&f.places)
        && let Err(x) = history::compare_places(&o, &p, &f.history, 1)
    {
        eprintln!("The changes to landmarks were not recorded: {x:#}");
    }
    let mut e = e;
    e.places = Some(p);
    if !s.partial {
        for (q, want) in KNOWN {
            let a = e.search(q, 5);
            let ok = a.results.first().is_some_and(|r| norm(&r.address).contains(&norm(want)));
            ensure!(ok, "'{q}' no longer finds '{want}'");
        }
    }
    swap(&new.0, &f.places, true)?;
    match date {
        Some(d) => std::fs::write(&seen, d)?,
        None => remove(&seen),
    }
    println!("Landmarks are now {n}, from the map of {day}");
    Ok(())
}
/// How long ago the map was last checked for news, or None if never.
pub fn age(f: &Files) -> Option<Duration> {
    SystemTime::now().duration_since(std::fs::metadata(f.checked()).ok()?.modified().ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_the_newest_national_file() {
        let u = |n: &str| serde_json::json!({ "url": format!("https://x/download/{n}") });
        let l = serde_json::json!({ "result": { "resources": [
            u("g-naf_aug26_allstates_gda2020_psv_1024.zip"), u("g-naf_nov26_allstates_gda94_psv_1025.zip"),
            u("g-naf_nov26_allstates_gda2020_psv_1025.zip"), u("g-naf_nov25_allstates_gda2020_psv_1021.zip"),
            u("report.pdf"), { "url": null } ] } });
        assert_eq!(newest(&l).unwrap(), "https://x/download/g-naf_nov26_allstates_gda2020_psv_1025.zip");
        assert_eq!(newest(&serde_json::json!({})), None);
    }
}
