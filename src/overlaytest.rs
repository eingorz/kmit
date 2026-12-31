//! Milestone 0: red click-through X11 boxes, one per monitor, to check that an
//! override-redirect window stays above a fullscreen Wayland window.

use std::time::{Duration, Instant};

use anyhow::Result;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, StackMode, WindowClass,
};

pub fn run(seconds: u64) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let monitors = conn.randr_get_monitors(root, true)?.reply()?.monitors;
    let mut windows = Vec::new();
    for m in monitors {
        let win = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            root,
            m.x + 40,
            m.y + 40,
            360,
            120,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0x00ff_0000),
        )?;
        // An empty input region lets clicks through.
        conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[])?;
        conn.map_window(win)?;
        windows.push(win);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        for &win in &windows {
            conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        }
        conn.flush()?;
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}
