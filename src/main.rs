mod app;
mod capture;
mod config;
mod dmabuf;
mod focused;
mod ipc;
mod notify;
mod overlay;
mod probe;
mod render;
mod sensors;
mod settings;
mod state;
mod stats;
mod tray;

use std::path::PathBuf;

use anyhow::{Result, bail};

const USAGE: &str = "Kmit shows the FPS of any window as an overlay.

Usage:
  kmit                pick a window and show its FPS
  kmit toggle         hide or show the overlay; if none runs, measure the focused
                      window (GNOME) or ask, as set; --pick always asks
  kmit compare        keep the average FPS as the baseline to compare with
  kmit compare clear  forget the baseline
  kmit settings       open the settings window
  kmit stop           close the overlay
  kmit --help         show this help";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => app::run(app::Options::default()),
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("run") => app::run(options(&args[1..])?),
        Some("toggle") => app::run(app::Options {
            toggle: true,
            ..options(&args[1..])?
        }),
        Some("compare") => compare(&args[1..]),
        Some("settings") => settings::run(settings_options(&args[1..])?),
        Some("stop") => ipc::stop().map(drop),
        // Used by scripts/compare_mangohud.py.
        Some("probe") => probe::run(&args[1..]),
        _ => bail!("unknown command\n\n{USAGE}"),
    }
}

fn compare(args: &[String]) -> Result<()> {
    let command = match args {
        [] => "compare",
        [clear] if clear == "clear" => "compare clear",
        _ => bail!("{USAGE}"),
    };
    match ipc::ask(command) {
        Some(reply) => println!("{reply}"),
        // Nothing is running that would have to hear of it.
        None if command == "compare clear" => state::clear_baseline()?,
        None => bail!("Nothing is being measured. Start with `kmit`."),
    }
    Ok(())
}

/// `kmit run [--demo [--rate FILE]] [--config FILE] [--dump FILE.png]`
fn options(args: &[String]) -> Result<app::Options> {
    let mut options = app::Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => options.demo = true,
            "--pick" => options.pick = true,
            "--rate" => options.rate = args.next().map(PathBuf::from),
            "--config" => options.config = args.next().map(PathBuf::from),
            "--dump" => options.dump = args.next().map(PathBuf::from),
            _ => bail!("{USAGE}"),
        }
    }
    Ok(options)
}

/// `kmit settings [--config FILE] [--screenshot FILE.png --width N --height N]`
fn settings_options(args: &[String]) -> Result<settings::Options> {
    let mut options = settings::Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let Some(value) = args.next() else {
            bail!("{USAGE}");
        };
        match arg.as_str() {
            "--config" => options.config = Some(value.into()),
            "--screenshot" => options.screenshot = Some(value.into()),
            "--width" => options.width = Some(value.parse()?),
            "--height" => options.height = Some(value.parse()?),
            _ => bail!("{USAGE}"),
        }
    }
    Ok(options)
}
