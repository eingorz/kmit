//! One running instance per session, stopped through a unix socket.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};

fn path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(dir).join("kmit.sock"))
}

/// Ask a running instance to quit. Returns false if there was none.
pub fn stop() -> Result<bool> {
    let Ok(mut stream) = UnixStream::connect(path()?) else {
        return Ok(false);
    };
    stream.write_all(b"stop")?;
    stream.shutdown(std::net::Shutdown::Write)?;
    // The reply is the connection closing as the process exits.
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let _ = stream.read(&mut [0]);
    Ok(true)
}

/// Replace any running instance and call `on_stop` when asked to quit.
pub fn serve(on_stop: impl Fn() + Send + 'static) -> Result<()> {
    stop()?;
    let path = path()?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).context("cannot create the control socket")?;
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for mut stream in listener.incoming().flatten() {
            let mut command = String::new();
            if stream.read_to_string(&mut command).is_ok() && command == "stop" {
                // Kept open until the process exits.
                held.push(stream);
                on_stop();
            }
        }
    });
    Ok(())
}
