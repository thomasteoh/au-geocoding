mod auto;
mod data;
mod exact;
mod http;
mod reverse;
mod store;
mod typo;
mod util;
use std::path::Path;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = Path::new("data/bench");
    if a[1] == "extract" {
        return data::extract(&a[2], dir);
    }
    if a[1] == "http" {
        return http::run(&a[2], &a[3], &a[4], a[5].parse()?);
    }
    let d = data::load(dir)?;
    match a[1].as_str() {
        "exact" => exact::run(&d),
        "typo" => typo::run(&d),
        "auto" => auto::run(&d),
        "reverse" => reverse::run(&d),
        "store" => store::run(&d),
        x => anyhow::bail!("unknown {x}"),
    }
}
