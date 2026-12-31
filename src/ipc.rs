//! One running instance per session, stopped through a unix socket.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};

pub const PICKING: &str = "picking";

fn path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(dir).join("kmit.sock"))
}

fn connect() -> Option<UnixStream> {
    let stream = UnixStream::connect(path().ok()?).ok()?;
    let timeout = Some(Duration::from_millis(500));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    Some(stream)
}

fn write(stream: &mut UnixStream, command: &str) -> Option<()> {
    stream.write_all(command.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()
}

/// Send a command and wait for the answer; `None` without a running instance.
pub fn ask(command: &str) -> Option<String> {
    let mut stream = connect()?;
    write(&mut stream, command)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    Some(reply)
}

/// Ask a running instance to quit. Returns false if there was none.
pub fn stop() -> Result<bool> {
    let Ok(mut stream) = UnixStream::connect(path()?) else {
        return Ok(false);
    };
    stream.write_all(b"stop")?;
    stream.shutdown(std::net::Shutdown::Write)?;
    // The reply is the connection closing as the process exits.
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let _ = stream.read(&mut [0]);
    Ok(true)
}

/// What a running instance reports: `None` without one, else what it is
/// measuring, `picking` while its window picker is open, or nothing.
pub fn status() -> Option<String> {
    ask("status")
}

/// Held while deciding who the one instance is, so that two key presses in a
/// row cannot both start one.
fn lock() -> Result<std::fs::File> {
    let file = std::fs::File::create(path()?.with_extension("lock"))
        .context("cannot create the lock file")?;
    // SAFETY: the descriptor is open for as long as `file` lives.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error()).context("cannot lock");
    }
    Ok(file)
}

/// Become the running instance and answer commands with `handle`. A running
/// one is replaced, or, with `toggle`, told to show or hide its overlay, and
/// then this returns false. The reply to `stop` is the process exiting.
pub fn serve(toggle: bool, handle: impl Fn(&str) -> String + Send + 'static) -> Result<bool> {
    let _lock = lock()?;
    if toggle {
        if let Some(mut stream) = connect()
            && write(&mut stream, "toggle").is_some()
        {
            return Ok(false);
        }
    } else {
        stop()?;
    }
    let path = path()?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).context("cannot create the control socket")?;
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for mut stream in listener.incoming().flatten() {
            let mut command = String::new();
            // A client that never finishes must not block `kmit stop`.
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            if stream.read_to_string(&mut command).is_err() {
                continue;
            }
            if command == "stop" {
                // Kept open until the process exits.
                held.push(stream);
                handle(&command);
            } else {
                let _ = stream.write_all(handle(&command).as_bytes());
            }
        }
    });
    Ok(true)
}

fn settings_focus_file() -> Result<std::fs::File> {
    std::fs::File::create(path()?.with_extension("focus")).context("cannot create the focus file")
}

/// Held by the settings window while it has the keyboard focus. The lock goes
/// with the process, so a crash cannot leave it behind.
pub fn hold_settings_focus() -> Option<std::fs::File> {
    let file = settings_focus_file().ok()?;
    // SAFETY: the descriptor is open for as long as `file` lives.
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0).then_some(file)
}

/// Whether the focused window is Kmit's settings.
pub fn settings_focused() -> bool {
    settings_focus_file().is_ok_and(|file| {
        // SAFETY: as above.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) != 0 }
    })
}
