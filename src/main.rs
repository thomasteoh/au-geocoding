mod admin;
mod api;
mod backup;
mod brand;
mod build;
mod check;
mod context;
mod file;
mod gnaf;
mod history;
mod hydrate;
mod landmarks;
mod past;
mod places;
mod reverse;
mod search;
mod site;
mod store;
mod text;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};
#[derive(Parser)]
#[command(name = "geoau", version, about)]
struct Cli {
    /// The data folder, which holds everything geoau reads and writes
    #[arg(long, global = true, env = "GEOAU_DIR", default_value = "data")]
    dir: PathBuf,
    /// The address file, if it is not geoau.bin in the data folder
    #[arg(long, global = true, env = "GEOAU_DATA")]
    data: Option<PathBuf>,
    /// The landmarks file, if it is not places.bin in the data folder
    #[arg(long, global = true, env = "GEOAU_PLACES")]
    places: Option<PathBuf>,
    /// The database of keys, counts and difficult searches, if it is not geoau.db in the data folder
    #[arg(long, global = true, env = "GEOAU_DB")]
    db: Option<PathBuf>,
    /// The record of changes between releases, if it is not history.db in the data folder
    #[arg(long, global = true, env = "GEOAU_HISTORY")]
    history: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Run the website and API
    Serve {
        #[arg(long, env = "GEOAU_LISTEN", default_value = "127.0.0.1:8080")]
        listen: SocketAddr,
        /// Refuse API calls that have no key
        #[arg(long, env = "GEOAU_REQUIRE_KEY")]
        require_key: bool,
        /// Proxies whose X-Forwarded-For is believed, and which may read /metrics: addresses or ranges such as 10.89.0.0/16.
        /// This machine always is one
        #[arg(long, env = "GEOAU_TRUSTED_PROXY", value_delimiter = ',')]
        trusted_proxy: Vec<api::Range>,
        /// Check for a newer map this often, in days, and rebuild the landmarks. 0 is never
        #[arg(long, env = "GEOAU_REFRESH_DAYS", default_value_t = 0)]
        refresh_days: u64,
        /// Make a backup in this folder every day and keep the newest 14
        #[arg(long, env = "GEOAU_BACKUP_DIR")]
        backup_dir: Option<PathBuf>,
        #[command(flatten)]
        admin: admin::Options,
    },
    /// Fill the data folder, or bring it up to date. A running server picks up the result by itself
    Hydrate(hydrate::Sources),
    /// Copy what can't be made again (keys, logs, recorded changes and enrich.tsv) into one file. Safe while the server runs
    Backup {
        /// A file, a folder, or - for standard output
        out: String,
        /// Add the address and landmark files, so that the copy works without a new build
        #[arg(long)]
        full: bool,
        /// When backing up to a folder, how many backups to keep there
        #[arg(long, default_value_t = 14)]
        keep: usize,
    },
    /// Put back a backup, after checking all of it. The server must be stopped, or not yet have any data
    Restore {
        /// A file, or - for standard input
        from: String,
        /// Replace existing API keys. The replaced files are kept as *.prev.*
        #[arg(long)]
        force: bool,
    },
    /// Ask the server on this machine whether it is ready
    Health {
        #[arg(long, env = "GEOAU_LISTEN", default_value = "127.0.0.1:8080")]
        listen: SocketAddr,
    },
    /// Build the data file from a G-NAF release: the zip as downloaded, or the folder it unpacks to
    Build {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Shown to users, such as "G-NAF November 2026". Read from the release when left out
        #[arg(long)]
        release: Option<String>,
    },
    /// Build the landmarks file from an OpenStreetMap extract (.osm.pbf)
    Places {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Facts from other open data, made by scripts/enrich.py
        #[arg(long)]
        extra: Option<PathBuf>,
        /// Shown to users, such as "28 December 2026"
        #[arg(long)]
        release: String,
    },
    /// Check that a data file is whole: sorted, complete, and with no index that points nowhere
    Verify,
    /// Every landmark as tab-separated text, for scripts/enrich.py
    ListPlaces,
    /// Record what changed between two data files in the history file
    Compare {
        #[arg(long)]
        old: PathBuf,
        #[arg(long)]
        new: PathBuf,
        /// Accept a state losing more than 2% of its addresses
        #[arg(long)]
        force: bool,
    },
    /// Load the changes between past releases, found by scripts/past.py, into past.db
    Past {
        /// The folder the script filled
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Instead, measure how well rows of the current release agree with the data file
        #[arg(long)]
        agree: bool,
    },
    /// Add the changes between two landmark files to past.db
    PastPlaces {
        #[arg(long)]
        old: PathBuf,
        #[arg(long)]
        new: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Answer searches from the command line
    Search {
        #[arg(long)]
        suggest: bool,
        q: Vec<String>,
    },
    /// Measure accuracy and speed with a reference file, or with addresses sampled from the data
    Check {
        #[arg(long)]
        golden: Option<PathBuf>,
        #[arg(long, default_value_t = 10_000)]
        sample: usize,
        /// Print failures of one query style, "sure" for confident mistakes, or "all"
        #[arg(long)]
        show: Option<String>,
        /// Check the rules every answer must follow, over this many sampled addresses
        #[arg(long)]
        contract: Option<usize>,
        /// Write the sampled queries to this file and stop
        #[arg(long)]
        dump: Option<PathBuf>,
    },
    /// Create, list and revoke API keys
    Key {
        #[command(subcommand)]
        cmd: KeyCmd,
    },
    /// Show or change the name, colour, images and contact link of the website. An empty value puts back the default
    Brand {
        #[arg(long)]
        name: Option<String>,
        /// The accent colour, such as #00573f
        #[arg(long)]
        colour: Option<String>,
        /// A link for help, such as mailto:maps@example.com
        #[arg(long)]
        contact: Option<String>,
        /// An SVG, PNG, WebP or JPEG file for the top of each page, or - for standard input
        #[arg(long)]
        logo: Option<String>,
        /// The same for the browser tab
        #[arg(long)]
        icon: Option<String>,
    },
    /// The searches geoau has most trouble with, and what users reported
    Report {
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
}
#[derive(Subcommand)]
enum KeyCmd {
    Add { name: String },
    List,
    Revoke { name: String },
}

fn engine(p: &Path) -> Result<search::Engine> {
    Ok(search::Engine::new(file::Data::open(p)?))
}
/// With landmarks too, when there is a file of them.
pub fn full(data: &Path, places: &Path) -> Result<search::Engine> {
    let mut e = engine(data)?;
    if places.exists() {
        e.places = Some(places::Places::open(places)?);
    }
    Ok(e)
}
struct Run {
    f: hydrate::Files,
    cmd: Cmd,
}
#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();
    let c = Cli::parse();
    let or = |p: Option<PathBuf>, n: &str| p.unwrap_or_else(|| c.dir.join(n));
    let c = Run {
        f: hydrate::Files {
            data: or(c.data, "geoau.bin"),
            places: or(c.places, "places.bin"),
            db: or(c.db, "geoau.db"),
            history: or(c.history, "history.db"),
            dir: c.dir,
        },
        cmd: c.cmd,
    };
    match c.cmd {
        Cmd::Serve { listen, require_key, trusted_proxy, refresh_days, backup_dir, admin } => {
            let admin = admin::settings(admin)?.map(Into::into);
            let set = api::Settings { listen, open: !require_key, proxies: trusted_proxy, refresh_days, backup_dir, admin };
            api::run(c.f, set).await
        }
        Cmd::Hydrate(s) => hydrate::run(&c.f, &s),
        Cmd::Backup { out, full, keep } => backup::run(&c.f, &out, full, keep),
        Cmd::Restore { from, force } => backup::restore(&c.f, &from, force),
        Cmd::Health { listen } => {
            let at = if listen.ip().is_unspecified() { SocketAddr::from(([127, 0, 0, 1], listen.port())) } else { listen };
            println!("{}", ureq::get(format!("http://{at}/healthz")).call()?.body_mut().read_to_string()?);
            Ok(())
        }
        Cmd::Build { from, out, release } => {
            let part = out.with_extension("part");
            let g = gnaf::Release::open(&from)?;
            let release = release.or_else(|| g.name()).context("the release has no name; give one with --release")?;
            build::build(&g, &part, &release)?;
            file::verify(&part)?;
            std::fs::rename(part, out)?;
            Ok(())
        }
        Cmd::Places { from, out, extra, release } => {
            let part = out.with_extension("part");
            places::build(&engine(&c.f.data)?, &from, extra.as_deref(), &part, &release)?;
            places::Places::open(&part)?;
            Ok(std::fs::rename(part, out)?)
        }
        Cmd::Verify => file::verify(&c.f.data),
        Cmd::ListPlaces => {
            use std::io::Write;
            let p = places::Places::open(&c.f.places)?;
            let mut o = std::io::BufWriter::new(std::io::stdout().lock());
            for (i, s) in p.spots.iter().enumerate() {
                let (a, by) = p.street_address(i as u32).unwrap_or_default();
                let (n, k, f) = (p.names.get(s.name), p.kinds.get(s.kind as u32), p.source(i as u32));
                writeln!(
                    o,
                    "{}\t{n}\t{k}\t{}\t{}\t{}\t{}\t{a}\t{by}\t{f}\t{}",
                    s.osm,
                    s.lat,
                    s.lon,
                    s.reach,
                    text::STATES[s.state as usize],
                    p.subs.get(s.suburb)
                )?;
            }
            Ok(())
        }
        Cmd::Compare { old, new, force } => history::compare(&engine(&old)?, &engine(&new)?, &c.f.history, force),
        Cmd::Past { from, out, agree } => {
            let e = engine(&c.f.data)?;
            if agree { past::agree(&e, &from) } else { past::load(&e, &from, &out, &c.f.history) }
        }
        Cmd::PastPlaces { old, new, out } => {
            history::compare_places(&places::Places::open(&old)?, &places::Places::open(&new)?, &out, history::PAST)
        }
        Cmd::Search { suggest, q } => {
            let e = full(&c.f.data, &c.f.places)?;
            for q in q {
                println!(
                    "{}",
                    if suggest {
                        serde_json::to_string_pretty(&e.suggest(&q, 6, true))?
                    } else {
                        serde_json::to_string_pretty(&e.search(&q, 5))?
                    }
                );
            }
            Ok(())
        }
        Cmd::Check { golden, sample, show, contract, dump } => {
            let e = full(&c.f.data, &c.f.places)?;
            if let Some(f) = dump {
                return check::dump(&e, sample, &f);
            }
            if let Some(n) = contract {
                return check::contract(&e, n);
            }
            match golden {
                Some(g) => check::golden(&e, &g),
                None => check::sample(&e, sample, show.as_deref()),
            }
        }
        Cmd::Key { cmd } => {
            let d = store::open(&c.f.db)?;
            match cmd {
                KeyCmd::Add { name } => println!("{}\nThis is the only time the key is shown.", store::add_key(&d, &name)?),
                KeyCmd::List => {
                    let mut q = d.prepare("SELECT name,created,coalesce('revoked '||revoked,'active') FROM key ORDER BY created")?;
                    let mut r = q.query([])?;
                    while let Some(x) = r.next()? {
                        println!("{}\t{}\t{}", x.get::<_, String>(0)?, x.get::<_, String>(1)?, x.get::<_, String>(2)?);
                    }
                }
                KeyCmd::Revoke { name } => {
                    anyhow::ensure!(store::revoke(&d, &name)?, "no active key named {name}");
                    println!("Revoked. The server stops accepting it within 5 seconds.");
                }
            }
            Ok(())
        }
        Cmd::Brand { name, colour, contact, logo, icon } => {
            let mut d = store::open(&c.f.db)?;
            let t = d.transaction()?;
            for (k, v) in [("name", name), ("colour", colour), ("contact", contact)] {
                if let Some(v) = v {
                    brand::set(&t, k, v.as_bytes())?;
                }
            }
            for (k, v) in [("logo", logo), ("icon", icon)] {
                if let Some(v) = v {
                    let mut b = vec![];
                    match v.as_str() {
                        "" => {}
                        "-" => _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut b)?,
                        f => b = std::fs::read(f).with_context(|| format!("reading {f}"))?,
                    }
                    brand::set(&t, k, &b)?;
                }
            }
            t.commit()?;
            let b = brand::load(&d)?;
            let image = |i: Option<brand::Image>| i.map_or("default".into(), |i| format!("{}, {} bytes", i.kind, i.bytes.len()));
            println!(
                "name     {}\ncolour   {}\ncontact  {}",
                b.name,
                b.colour.as_deref().unwrap_or("default"),
                b.contact.as_deref().unwrap_or("none")
            );
            println!("logo     {}\nicon     {}", image(b.logo), image(b.icon));
            Ok(())
        }
        Cmd::Report { limit } => {
            let d = store::open(&c.f.db)?;
            let dump = |title: &str, sql: &str| -> Result<()> {
                println!("{title}");
                let mut q = d.prepare(sql)?;
                let n = q.column_count();
                let mut r = q.query([])?;
                while let Some(x) = r.next()? {
                    println!(
                        "  {}",
                        (0..n)
                            .map(|i| match x.get_ref(i) {
                                Ok(rusqlite::types::ValueRef::Integer(v)) => v.to_string(),
                                Ok(v) => v.as_str().unwrap_or("").to_string(),
                                _ => String::new(),
                            })
                            .collect::<Vec<_>>()
                            .join("\t")
                    );
                }
                println!();
                Ok(())
            };
            dump(
                "Last 30 days: endpoint, outcome, count",
                "SELECT endpoint,outcome,sum(n) FROM count WHERE day>date('now','-30 days') GROUP BY 1,2 ORDER BY 1,3 DESC",
            )?;
            dump(
                "Hardest searches: times, reason, query, best answer",
                &format!("SELECT n,reason,query,answer FROM hard ORDER BY n DESC,last DESC LIMIT {limit}"),
            )?;
            dump(
                "Reported by users: day, query, expected, comment",
                &format!("SELECT day,query,expected,comment FROM feedback ORDER BY id DESC LIMIT {limit}"),
            )
        }
    }
}
