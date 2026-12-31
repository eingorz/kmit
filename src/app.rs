//! `kmit`: pick a window, then keep the overlay up to date until it closes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::capture::{self, Event, Portal};
use crate::config::{self, Metric};
use crate::render::{Data, Renderer};
use crate::sensors::Sensors;
use crate::stats::{self, FrameStats, monotonic_ns};
use crate::{ipc, overlay, tray};

const TICK: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Options {
    /// Synthetic frames instead of a picked window.
    pub demo: bool,
    pub config: Option<PathBuf>,
    /// Save what the overlay window holds after a few seconds, then quit.
    pub dump: Option<PathBuf>,
}

pub fn run(options: Options) -> Result<()> {
    let stopping = Arc::new(AtomicBool::new(false));
    let capturing = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(Mutex::new(FrameStats::new()));
    let stop: Arc<dyn Fn() + Send + Sync> = {
        let (stopping, capturing) = (stopping.clone(), capturing.clone());
        Arc::new(move || {
            stopping.store(true, Ordering::SeqCst);
            // While the picker is open there is nothing to shut down.
            if !capturing.load(Ordering::SeqCst) {
                std::process::exit(0);
            }
        })
    };
    {
        let (stop, stats) = (stop.clone(), stats.clone());
        let capturing = capturing.clone();
        ipc::serve(
            move || stop(),
            move || {
                if !capturing.load(Ordering::SeqCst) {
                    return ipc::PICKING.into();
                }
                let now = monotonic_ns();
                let stats = stats.lock().unwrap();
                stats::encode(
                    stats.reading(now),
                    stats.average_fps(now),
                    &stats.intervals_ms(now.saturating_sub(10_000_000_000)),
                )
            },
        )?;
    }
    // Held for as long as the overlay runs; `None` where there is no tray.
    let _tray = tray::show(stop, options.config.clone());

    let runtime = tokio::runtime::Runtime::new()?;
    let (stop_capture, stop_rx) = capture::stop_channel();
    let mut portal = None;
    let source: JoinHandle<Result<()>> = if options.demo {
        demo(stats.clone(), stopping.clone())
    } else {
        let Some(picked) = runtime.block_on(Portal::pick_window())? else {
            return Ok(());
        };
        let fd = runtime.block_on(picked.pipewire_fd())?;
        let node = portal.insert(picked).node_id;
        let stats = stats.clone();
        std::thread::spawn(move || {
            capture::run(fd, node, 0, stop_rx, move |event| {
                if let Event::Frame { pts_ns, .. } = event {
                    stats.lock().unwrap().push(pts_ns);
                }
            })
        })
    };
    capturing.store(true, Ordering::SeqCst);

    let result = display(&options, &stats, &stopping, &source);

    let _ = stop_capture.send(capture::Stop);
    stopping.store(true, Ordering::SeqCst);
    let captured = source
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("capture thread panicked")));
    drop(portal);
    result.and(captured)
}

/// Draw until the frame source ends or someone asks us to stop.
fn display(
    options: &Options,
    stats: &Mutex<FrameStats>,
    stopping: &AtomicBool,
    source: &JoinHandle<Result<()>>,
) -> Result<()> {
    let path = options.config.clone().unwrap_or_else(config::default_path);
    let mut watcher = config::Watcher::new(path);
    let mut sensors = Sensors::new();
    let mut renderer = Renderer::new();
    let mut overlay = overlay::create()?;
    let mut data = Data::default();
    let mut drawn = None;
    let mut refreshed: Option<Instant> = None;
    let started = Instant::now();

    while !stopping.load(Ordering::SeqCst) && !source.is_finished() {
        let changed = watcher.poll();
        let config = &watcher.config;
        let interval = Duration::from_millis(config.interval_ms.clamp(100, 5000));
        let now = monotonic_ns();
        // Half a tick of slack, or 250 ms would become 300.
        if changed || refreshed.is_none_or(|t| t.elapsed() + TICK / 2 >= interval) {
            refreshed = Some(Instant::now());
            let stats = stats.lock().unwrap();
            data.reading = stats.reading(now);
            data.average_fps = stats.average_fps(now);
            drop(stats);
            data.sensors = sensors.sample(config.gpu);
        }
        // The graph moves every tick; numbers only every interval.
        if config.active_rows().concat().contains(&Metric::Graph) {
            data.intervals_ms = stats
                .lock()
                .unwrap()
                .intervals_ms(now.saturating_sub(config.graph.span_ns()));
        }
        let scale = overlay.scale();
        let key = (data.clone(), scale);
        if changed || drawn.as_ref() != Some(&key) {
            let image = renderer.render(config, &data, scale);
            overlay.show(&image.pixmap, &config.placement)?;
            drawn = Some(key);
        }
        overlay.pump()?;

        if let Some(path) = &options.dump
            && started.elapsed() > Duration::from_secs(4)
        {
            let pixmap = overlay
                .capture()?
                .context("this backend cannot read its window back")?;
            pixmap.save_png(path)?;
            break;
        }
        std::thread::sleep(TICK);
    }
    Ok(())
}

/// About 144 FPS with a little jitter and an occasional hitch.
fn demo(stats: Arc<Mutex<FrameStats>>, stopping: Arc<AtomicBool>) -> JoinHandle<Result<()>> {
    std::thread::spawn(move || {
        let mut next = monotonic_ns();
        let mut n = 0u64;
        while !stopping.load(Ordering::SeqCst) {
            let jitter = (n * 7919 % 11) * 60_000;
            let hitch = if n % 211 == 210 { 14_000_000 } else { 0 };
            next += 6_644_000 + jitter + hitch;
            std::thread::sleep(Duration::from_nanos(next.saturating_sub(monotonic_ns())));
            stats.lock().unwrap().push(next);
            n += 1;
        }
        Ok(())
    })
}
