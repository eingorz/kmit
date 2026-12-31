mod capture;
mod dmabuf;
mod overlaytest;
mod probe;
mod stats;

use anyhow::{bail, Result};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("probe") => probe::run(&args[1..]),
        Some("overlay-test") => overlaytest::run(args.get(1).map_or(Ok(10), |s| s.parse())?),
        _ => bail!("usage: kmit probe [--log DIR] | overlay-test [SECONDS]"),
    }
}
