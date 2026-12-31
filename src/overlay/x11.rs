//! XWayland override-redirect window, for compositors without layer-shell
//! (GNOME). Mutter keeps such windows above fullscreen ones.

use anyhow::{Context, Result};
use tiny_skia::Pixmap;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
    CreateWindowAux, EventMask, ImageFormat, PropMode, StackMode, VisualClass, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::{Overlay, position};
use crate::config::Placement;

pub struct X11Overlay {
    conn: RustConnection,
    root: u32,
    window: u32,
    gc: u32,
    /// Premultiplied BGRA, as the server wants it.
    image: Vec<u8>,
    geometry: (i32, i32, u16, u16),
    mapped: bool,
}

impl X11Overlay {
    pub fn new() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).context("cannot reach the X server")?;
        let screen = &conn.setup().roots[screen];
        let root = screen.root;
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| &d.visuals)
            .find(|v| v.class == VisualClass::TRUE_COLOR)
            .context("no 32-bit visual for transparency")?
            .visual_id;
        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
        let window = conn.generate_id()?;
        conn.create_window(
            32,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &CreateWindowAux::new()
                .override_redirect(1)
                .colormap(colormap)
                .background_pixel(0)
                .border_pixel(0)
                .event_mask(EventMask::EXPOSURE),
        )?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"kmit overlay",
        )?;
        // An empty input region lets every click through.
        conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &[],
        )?
        .check()?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, window, &CreateGCAux::new())?;
        conn.flush()?;
        Ok(Self {
            conn,
            root,
            window,
            gc,
            image: Vec::new(),
            geometry: (0, 0, 1, 1),
            mapped: false,
        })
    }

    /// (x, y, width, height) of the named monitor, else the primary one.
    fn monitor(&self, name: Option<&str>) -> Result<(i32, i32, i32, i32)> {
        let monitors = self
            .conn
            .randr_get_monitors(self.root, true)?
            .reply()?
            .monitors;
        let named = name.and_then(|name| {
            monitors.iter().find(|m| {
                self.conn
                    .get_atom_name(m.name)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .is_some_and(|r| r.name == name.as_bytes())
            })
        });
        let m = named
            .or_else(|| monitors.iter().find(|m| m.primary))
            .or_else(|| monitors.first())
            .context("no monitor")?;
        Ok((m.x.into(), m.y.into(), m.width.into(), m.height.into()))
    }

    fn paint(&self) -> Result<()> {
        let (_, _, width, height) = self.geometry;
        if self.image.len() == usize::from(width) * usize::from(height) * 4 {
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.window,
                self.gc,
                width,
                height,
                0,
                0,
                0,
                32,
                &self.image,
            )?;
        }
        Ok(())
    }
}

pub fn primary_monitor() -> Result<Option<String>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let monitors = conn.randr_get_monitors(root, true)?.reply()?.monitors;
    let Some(monitor) = monitors.iter().find(|m| m.primary) else {
        return Ok(None);
    };
    let name = conn.get_atom_name(monitor.name)?.reply()?.name;
    Ok(String::from_utf8(name).ok())
}

impl Overlay for X11Overlay {
    fn show(&mut self, pixmap: &Pixmap, placement: &Placement) -> Result<()> {
        let size = (pixmap.width() as i32, pixmap.height() as i32);
        let (mx, my, mw, mh) = self.monitor(placement.monitor.as_deref())?;
        let (x, y) = position((mw, mh), size, placement.anchor, placement.margin);
        let geometry = (mx + x, my + y, size.0 as u16, size.1 as u16);
        if geometry != self.geometry || !self.mapped {
            self.conn.configure_window(
                self.window,
                &ConfigureWindowAux::new()
                    .x(geometry.0)
                    .y(geometry.1)
                    .width(u32::from(geometry.2))
                    .height(u32::from(geometry.3)),
            )?;
            self.geometry = geometry;
        }
        self.image.clear();
        self.image.extend(
            pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], p[3]]),
        );
        if !self.mapped {
            self.conn.map_window(self.window)?;
            self.mapped = true;
        }
        self.paint()?;
        self.conn.flush()?;
        Ok(())
    }

    fn hide(&mut self) -> Result<()> {
        if self.mapped {
            self.conn.unmap_window(self.window)?;
            self.conn.flush()?;
            self.mapped = false;
        }
        Ok(())
    }

    fn room(&mut self, placement: &Placement) -> Option<f32> {
        let (_, _, width, _) = self.monitor(placement.monitor.as_deref()).ok()?;
        Some((width - 2 * placement.margin.max(0)) as f32)
    }

    fn pump(&mut self) -> Result<()> {
        while let Some(event) = self.conn.poll_for_event()? {
            if let Event::Expose(_) = event {
                self.paint()?;
            }
        }
        self.conn.configure_window(
            self.window,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?;
        self.conn.flush()?;
        Ok(())
    }

    fn capture(&mut self) -> Result<Option<Pixmap>> {
        let (_, _, width, height) = self.geometry;
        let reply = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.window, 0, 0, width, height, !0)?
            .reply()?;
        let mut pixmap =
            Pixmap::new(width.into(), height.into()).context("empty overlay window")?;
        for (out, p) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(reply.data.as_chunks::<4>().0)
        {
            out.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
        Ok(Some(pixmap))
    }
}
