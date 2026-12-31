//! `kmit probe`: print the FPS of a picked window and log every timestamp, to
//! compare them with another tool.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::capture::{self, Event, Portal};
use crate::stats::{FrameStats, monotonic_ns};

pub fn run(args: &[String]) -> Result<()> {
    let dir: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--log")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let node: Option<u32> = args
        .iter()
        .position(|a| a == "--node")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.parse())
        .transpose()?;
    let runtime = tokio::runtime::Runtime::new()?;
    let portal = match node {
        Some(_) => None,
        None => match runtime.block_on(Portal::pick_window())? {
            Some(portal) => Some(portal),
            None => return Ok(()),
        },
    };
    let node_id = portal
        .as_ref()
        .map(|p| p.node_id)
        .or(node)
        .context("no node")?;
    let connect = || -> Result<OwnedFd> {
        match &portal {
            Some(p) => runtime.block_on(p.pipewire_fd()),
            // Development only: talk to the session's PipeWire directly.
            None => {
                let dir = std::env::var("XDG_RUNTIME_DIR")?;
                Ok(UnixStream::connect(format!("{dir}/pipewire-0"))?.into())
            }
        }
    };
    let fd = connect()?;

    let mut log = match &dir {
        Some(d) => {
            fs::create_dir_all(d)?;
            Some(BufWriter::new(
                File::create(d.join("frames.csv")).context("frames.csv")?,
            ))
        }
        None => None,
    };
    let stats = Arc::new(Mutex::new((FrameStats::new(), 0u64)));
    let shared = stats.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let s = shared.lock().unwrap();
            match s.0.reading(monotonic_ns()) {
                Some(r) => println!(
                    "fps {:7.1}  frametime {:6.2} ms  1% low {:7.1}  missed {}",
                    r.fps, r.frametime_ms, r.low_1pct_fps, s.1
                ),
                None => println!("fps       -"),
            }
        }
    });

    // "control" on stdin reconnects with Mutter's default 60 FPS cap, to show
    // that asking for 0/1 is what removes it.
    let (stop_tx, stop_rx) = capture::stop_channel();
    let control = Arc::new(AtomicBool::new(false));
    let wanted = control.clone();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() && line.trim() == "control" {
            wanted.store(true, Ordering::SeqCst);
            let _ = stop_tx.send(capture::Stop);
        }
    });

    let mut last_seq = None::<u64>;
    let shared = stats.clone();
    capture::run(Some(fd), node_id, 0, stop_rx, move |event| match event {
        Event::Format {
            width,
            height,
            max_framerate: (num, denom),
            dmabuf,
        } => println!(
            "format {width}x{height}, maxFramerate {num}/{denom}, {}",
            if dmabuf {
                "DMA-BUF"
            } else {
                "shared memory (fallback)"
            }
        ),
        Event::Frame { pts_ns, seq } => {
            let mut s = shared.lock().unwrap();
            // A jump in the sequence number is a frame we never saw.
            if let Some(last) = last_seq.replace(seq) {
                s.1 += seq.saturating_sub(last + 1);
            }
            s.0.push(pts_ns);
            if let Some(log) = &mut log {
                let _ = writeln!(log, "{pts_ns},{seq},{}", monotonic_ns());
            }
        }
        Event::Skipped => {}
    })?;

    if control.load(Ordering::SeqCst) {
        println!("control: maxFramerate 60/1");
        let mut log = match &dir {
            Some(d) => Some(BufWriter::new(File::create(d.join("control.csv"))?)),
            None => None,
        };
        let (_stop_tx, stop_rx) = capture::stop_channel();
        capture::run(Some(connect()?), node_id, 60, stop_rx, move |event| {
            if let (Event::Frame { pts_ns, seq }, Some(log)) = (event, &mut log) {
                let _ = writeln!(log, "{pts_ns},{seq},{}", monotonic_ns());
                let _ = log.flush();
            }
        })?;
    }
    println!("window closed");
    Ok(())
}
