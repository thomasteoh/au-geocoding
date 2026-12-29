mod api;
mod build;
mod check;
mod context;
mod file;
mod history;
mod landmarks;
mod places;
mod reverse;
mod search;
mod site;
mod store;
mod text;
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};
#[derive(Parser)]
#[command(name = "geoau", version, about)]
struct Cli {
    /// The data file made by `geoau build`
    #[arg(long, global = true, env = "GEOAU_DATA", default_value = "data/geoau.bin")]
    data: PathBuf,
    /// The landmarks file made by `geoau places`. Without it only addresses are searched
    #[arg(long, global = true, env = "GEOAU_PLACES", default_value = "data/places.bin")]
    places: PathBuf,
    /// Where keys, counts and difficult searches are kept
    #[arg(long, global = true, env = "GEOAU_DB", default_value = "data/geoau.db")]
    db: PathBuf,
    /// Changes between data releases, made by `geoau compare`
    #[arg(long, global = true, env = "GEOAU_HISTORY", default_value = "data/history.db")]
    history: PathBuf,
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
    },
    /// Build the data file from a SQLite copy of G-NAF
    Build {
        #[arg(long)]
        from: String,
        #[arg(long)]
        out: PathBuf,
        /// Shown to users, such as "G-NAF November 2026"
        #[arg(long)]
        release: String,
        /// The folder of G-NAF files holding *_ADDRESS_FEATURE_psv.psv, which links old addresses to new ones
        #[arg(long)]
        links: Option<PathBuf>,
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
fn full(data: &Path, places: &Path) -> Result<search::Engine> {
    let mut e = engine(data)?;
    if places.exists() {
        e.places = Some(places::Places::open(places)?);
    }
    Ok(e)
}
#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();
    let c = Cli::parse();
    match c.cmd {
        Cmd::Serve { listen, require_key } => {
            let t = std::time::Instant::now();
            let e = full(&c.data, &c.places)?;
            e.d.warm();
            tracing::info!("{} with {} addresses ready in {:.2}s", e.d.meta.get(0), e.current, t.elapsed().as_secs_f32());
            if let Some(p) = &e.places {
                p.warm();
                tracing::info!("{} landmarks, map of {}", p.spots.len(), p.meta.get(0));
            }
            let s = site::Site::new(e.current, e.places.as_ref().map_or(0, |p| p.spots.len()), e.d.meta.get(0));
            api::serve(api::App::new(e, store::Store::start(&c.db)?, history::History::new(c.history), s, !require_key), listen).await
        }
        Cmd::Build { from, out, release, links } => {
            let part = out.with_extension("part");
            build::build(&from, links.as_deref(), &part, &release)?;
            file::verify(&part)?;
            std::fs::rename(part, out)?;
            Ok(())
        }
        Cmd::Places { from, out, extra, release } => {
            let part = out.with_extension("part");
            places::build(&engine(&c.data)?, &from, extra.as_deref(), &part, &release)?;
            places::Places::open(&part)?;
            Ok(std::fs::rename(part, out)?)
        }
        Cmd::Verify => file::verify(&c.data),
        Cmd::ListPlaces => {
            use std::io::Write;
            let p = places::Places::open(&c.places)?;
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
        Cmd::Compare { old, new, force } => history::compare(&engine(&old)?, &engine(&new)?, &c.history, force),
        Cmd::Search { suggest, q } => {
            let e = full(&c.data, &c.places)?;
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
            let e = full(&c.data, &c.places)?;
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
            let d = store::open(&c.db)?;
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
                    anyhow::ensure!(
                        d.execute("UPDATE key SET revoked=date('now') WHERE name=? AND revoked IS NULL", [&name])? == 1,
                        "no active key named {name}"
                    );
                    println!("Revoked. The server stops accepting it within 5 seconds.");
                }
            }
            Ok(())
        }
        Cmd::Report { limit } => {
            let d = store::open(&c.db)?;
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
