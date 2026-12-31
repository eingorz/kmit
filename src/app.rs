//! `kmit`: pick a window, then keep the overlay up to date until it closes.

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::runtime::Runtime;

use crate::capture::{self, Event, Portal};
use crate::config::{self, Metric, ToggleWindow};
use crate::focused::Focused;
use crate::render::{Compare, Data, Renderer};
use crate::sensors::Sensors;
use crate::state::{self, Baseline, Run};
use crate::stats::{self, FrameStats, monotonic_ns};
use crate::{ipc, notify, overlay, tray};

const TICK: Duration = Duration::from_millis(100);
/// How long the overlay says that there are too few frames for a baseline.
const FLASH: Duration = Duration::from_secs(4);
/// How long the focused window's stream has to agree on a format.
const NEGOTIATE: Duration = Duration::from_secs(2);

/// Set by `SIGINT` and `SIGTERM`, so that a run still ends with its summary.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct Options {
    /// Synthetic frames instead of a picked window.
    pub demo: bool,
    /// A file with the frame rate of the synthetic frames; 0 draws nothing.
    pub rate: Option<PathBuf>,
    pub config: Option<PathBuf>,
    /// Save what the overlay window holds after a few seconds, then quit.
    pub dump: Option<PathBuf>,
    /// Only show or hide the overlay if one is already running.
    pub toggle: bool,
    /// Ask for the window even where the settings say the focused one.
    pub pick: bool,
}

/// What the commands and the drawing loop share.
struct Shared {
    stats: Mutex<FrameStats>,
    stopping: AtomicBool,
    capturing: AtomicBool,
    hidden: AtomicBool,
    baseline: Mutex<Option<Baseline>>,
    flash: Mutex<Option<Instant>>,
    /// Cuts the wait for the next tick short.
    wake: Sender<()>,
    /// Seconds since the Unix epoch.
    started: u64,
}

impl Shared {
    /// One command from the socket or the tray menu; returns what to print.
    fn command(&self, command: &str) -> String {
        let reply = match command {
            "stop" => {
                self.stopping.store(true, Ordering::SeqCst);
                // While the picker is open there is nothing to shut down.
                if !self.capturing.load(Ordering::SeqCst) {
                    std::process::exit(0);
                }
                String::new()
            }
            "status" => self.status(),
            _ if !self.capturing.load(Ordering::SeqCst) => "Pick a window first.".into(),
            "toggle" => {
                self.hidden.fetch_xor(true, Ordering::SeqCst);
                String::new()
            }
            "compare" => self.set_baseline(),
            "compare clear" => match state::clear_baseline() {
                Ok(()) => {
                    *self.baseline.lock().unwrap() = None;
                    "Baseline cleared.".into()
                }
                Err(e) => format!("{e:#}"),
            },
            // What the overlay says, for scripted checks.
            "state" => {
                let compare = self.compare().map(|c| c.texts().join(" "));
                format!(
                    "hidden={} compare={}",
                    self.hidden.load(Ordering::SeqCst),
                    compare.unwrap_or_default()
                )
            }
            _ => String::new(),
        };
        let _ = self.wake.send(());
        reply
    }

    fn status(&self) -> String {
        if !self.capturing.load(Ordering::SeqCst) {
            return ipc::PICKING.into();
        }
        let now = monotonic_ns();
        let stats = self.stats.lock().unwrap();
        stats::encode(
            stats.reading(now),
            stats.average_fps(now),
            &stats.intervals_ms(now.saturating_sub(10_000_000_000)),
        )
    }

    fn set_baseline(&self) -> String {
        let average = self.stats.lock().unwrap().comparison();
        match average {
            Ok(fps) => {
                let baseline = Baseline {
                    fps,
                    saved: state::now(),
                };
                // Kept for this run even if it cannot be written.
                *self.baseline.lock().unwrap() = Some(baseline);
                match state::save_baseline(baseline) {
                    Ok(()) => format!("Baseline: {fps:.0} FPS."),
                    Err(e) => format!("Baseline: {fps:.0} FPS, not kept: {e:#}"),
                }
            }
            Err(seconds) => {
                *self.flash.lock().unwrap() = Some(Instant::now() + FLASH);
                format!(
                    "Too few frames for a baseline: {seconds} of {} s.",
                    stats::COMPARE_MIN_S
                )
            }
        }
    }

    /// The comparison line, while there is one to show.
    fn compare(&self) -> Option<Compare> {
        let baseline = *self.baseline.lock().unwrap();
        let flashing = self
            .flash
            .lock()
            .unwrap()
            .is_some_and(|until| Instant::now() < until);
        (baseline.is_some() || flashing).then(|| Compare {
            average: self.stats.lock().unwrap().comparison(),
            baseline: baseline.map(|b| b.fps),
            age: baseline
                .filter(|b| b.saved < self.started)
                .map(|b| age(state::now().saturating_sub(b.saved))),
        })
    }
}

/// How old a baseline from an earlier run is.
fn age(seconds: u64) -> String {
    match seconds {
        0..3600 => format!("{} min old", (seconds / 60).max(1)),
        3600..172_800 => format!("{} h old", seconds / 3600),
        _ => format!("{} d old", seconds / 86_400),
    }
}

pub fn run(options: Options) -> Result<()> {
    let (wake, woken) = mpsc::channel();
    let shared = Arc::new(Shared {
        stats: Mutex::new(FrameStats::new()),
        stopping: AtomicBool::new(false),
        capturing: AtomicBool::new(false),
        hidden: AtomicBool::new(false),
        baseline: Mutex::new(state::baseline()),
        flash: Mutex::new(None),
        wake,
        started: state::now(),
    });
    let commands = {
        let shared = shared.clone();
        move |command: &str| shared.command(command)
    };
    if !ipc::serve(options.toggle, commands.clone())? {
        return Ok(());
    }
    let path = options.config.clone().unwrap_or_else(config::default_path);
    let mut watcher = config::Watcher::new(path);
    let runtime = Runtime::new()?;
    // The focus is read first, before anything of ours could take it. The
    // settings window is Kmit's own and is never the one meant.
    let focused = (options.toggle
        && !options.pick
        && !options.demo
        && watcher.config.toggle_window == ToggleWindow::Focused
        && !ipc::settings_focused())
    .then(|| capture_focused(&runtime, &shared))
    .and_then(|started| {
        started
            .inspect_err(|e| eprintln!("kmit: cannot measure the focused window: {e:#}"))
            .ok()
    });
    // Held for as long as the overlay runs; `None` where there is no tray.
    let _tray = tray::show(Arc::new(commands), options.config.clone());

    let mut portal = None;
    let mut mutter = None;
    let (stop_capture, source) = if let Some((session, (stop_capture, source))) = focused {
        mutter = Some(session);
        (Some(stop_capture), source)
    } else if options.demo {
        (None, demo(shared.clone(), options.rate.clone()))
    } else {
        let Some(picked) = runtime.block_on(Portal::pick_window())? else {
            return Ok(());
        };
        let fd = runtime.block_on(picked.pipewire_fd())?;
        let node = portal.insert(picked).node_id;
        let (stop_capture, source) = start_capture(Some(fd), node, shared.clone(), None);
        (Some(stop_capture), source)
    };
    shared.capturing.store(true, Ordering::SeqCst);
    catch_signals();

    let result = display(&options, &shared, &mut watcher, &woken, &source);

    if let Some(stop_capture) = stop_capture {
        let _ = stop_capture.lock().unwrap().send(capture::Stop);
    }
    shared.stopping.store(true, Ordering::SeqCst);
    let captured = source
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("capture thread panicked")));
    drop(portal);
    drop(mutter);
    watcher.poll();
    report(&runtime, &shared, &watcher.config);
    result.and(captured)
}

/// The capture thread and what stops it, from this thread or a task.
type Capture = (Arc<Mutex<capture::StopSender>>, JoinHandle<Result<()>>);

/// Capture a PipeWire node; `ready` is told once its format is agreed.
fn start_capture(
    fd: Option<OwnedFd>,
    node: u32,
    shared: Arc<Shared>,
    ready: Option<Sender<()>>,
) -> Capture {
    let (stop, stop_rx) = capture::stop_channel();
    let source = std::thread::spawn(move || {
        capture::run(fd, node, 0, stop_rx, move |event| match event {
            Event::Frame { pts_ns, .. } => shared.stats.lock().unwrap().push(pts_ns),
            Event::Format { .. } => {
                if let Some(ready) = &ready {
                    let _ = ready.send(());
                }
            }
            Event::Skipped => {}
        })
    });
    (Arc::new(Mutex::new(stop)), source)
}

/// Measure the focused window. An error leaves nothing running.
fn capture_focused(runtime: &Runtime, shared: &Arc<Shared>) -> Result<(Focused, Capture)> {
    let session = runtime.block_on(Focused::record())?;
    let closed = runtime.block_on(session.closed())?;
    let (ready, format) = mpsc::channel();
    let (stop, source) = start_capture(None, session.node_id, shared.clone(), Some(ready));
    if format.recv_timeout(NEGOTIATE).is_err() {
        let _ = stop.lock().unwrap().send(capture::Stop);
        let reason = match source.join() {
            Ok(Err(e)) => format!("{e:#}"),
            _ => "no format was agreed".into(),
        };
        anyhow::bail!("{reason}");
    }
    let on_close = stop.clone();
    runtime.spawn(async move {
        closed.await;
        let _ = on_close.lock().unwrap().send(capture::Stop);
    });
    Ok((session, (stop, source)))
}

/// Keep the run and say how it went.
fn report(runtime: &Runtime, shared: &Shared, config: &config::Config) {
    let summary = shared.stats.lock().unwrap().summary();
    let Some(summary) = summary.filter(|s| s.seconds >= state::MIN_RUN_S) else {
        return;
    };
    let run = Run::new(summary, config.style.warn_below);
    if let Err(e) = state::add_run(run) {
        eprintln!("kmit: {e:#}");
    }
    if config.notify {
        notify::send(runtime, &run.text());
    }
}

fn catch_signals() {
    extern "C" fn caught(_: libc::c_int) {
        SIGNALLED.store(true, Ordering::SeqCst);
    }
    let handler = caught as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

/// Draw until the frame source ends or someone asks us to stop.
fn display(
    options: &Options,
    shared: &Shared,
    watcher: &mut config::Watcher,
    woken: &Receiver<()>,
    source: &JoinHandle<Result<()>>,
) -> Result<()> {
    let mut sensors = Sensors::new();
    let mut renderer = Renderer::new();
    let mut overlay = overlay::create()?;
    let mut data = Data::default();
    let mut drawn = None;
    let mut refreshed: Option<Instant> = None;
    let started = Instant::now();
    let mut commanded = false;

    while !shared.stopping.load(Ordering::SeqCst)
        && !SIGNALLED.load(Ordering::SeqCst)
        && !source.is_finished()
    {
        let changed = watcher.poll();
        let config = &watcher.config;
        let interval = Duration::from_millis(config.interval_ms.clamp(100, 5000));
        let now = monotonic_ns();
        shared
            .stats
            .lock()
            .unwrap()
            .set_limit(config.style.warn_below);
        // Half a tick of slack, or 250 ms would become 300.
        let due = changed || refreshed.is_none_or(|t| t.elapsed() + TICK / 2 >= interval);
        if due {
            refreshed = Some(Instant::now());
            let stats = shared.stats.lock().unwrap();
            data.reading = stats.reading(now);
            data.average_fps = stats.average_fps(now);
            drop(stats);
            data.sensors = sensors.sample(config.gpu);
        }
        // A command shows at once, not at the next refresh of the numbers.
        let compare = shared.compare();
        if due || commanded || compare.is_some() != data.compare.is_some() {
            data.compare = compare;
        }
        // The graph moves every tick; numbers only every interval.
        if config.active_rows().concat().contains(&Metric::Graph) {
            data.intervals_ms = shared
                .stats
                .lock()
                .unwrap()
                .intervals_ms(now.saturating_sub(config.graph.span_ns()));
        }
        if shared.hidden.load(Ordering::SeqCst) {
            if drawn.take().is_some() {
                overlay.hide()?;
            }
        } else {
            let scale = overlay.scale();
            let key = (data.clone(), scale);
            if changed || drawn.as_ref() != Some(&key) {
                let room = overlay.room(&config.placement);
                let image = renderer.render(config, &data, scale, room);
                overlay.show(&image.pixmap, &config.placement)?;
                drawn = Some(key);
            }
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
        commanded = woken.recv_timeout(TICK).is_ok();
    }
    Ok(())
}

/// About 144 FPS with a little jitter and an occasional hitch, or the steady
/// rate in the `rate` file.
fn demo(shared: Arc<Shared>, rate: Option<PathBuf>) -> JoinHandle<Result<()>> {
    std::thread::spawn(move || {
        let mut next = monotonic_ns();
        let mut n = 0u64;
        while !shared.stopping.load(Ordering::SeqCst) {
            let step = if let Some(path) = &rate {
                let fps: f64 = std::fs::read_to_string(path)
                    .ok()
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(0.0);
                if fps <= 0.0 {
                    std::thread::sleep(TICK);
                    continue;
                }
                (1e9 / fps) as u64
            } else {
                let jitter = (n * 7919 % 11) * 60_000;
                let hitch = if n % 211 == 210 { 14_000_000 } else { 0 };
                6_644_000 + jitter + hitch
            };
            // After standing still, carry on from now.
            if monotonic_ns().saturating_sub(next) > 200_000_000 {
                next = monotonic_ns();
            }
            next += step;
            std::thread::sleep(Duration::from_nanos(next.saturating_sub(monotonic_ns())));
            shared.stats.lock().unwrap().push(next);
            n += 1;
        }
        Ok(())
    })
}
