//! Showing the rendered overlay: always on top and transparent to clicks.

mod layer_shell;
mod x11;

use anyhow::Result;
use tiny_skia::Pixmap;

use crate::config::{Anchor, Placement};

pub trait Overlay {
    /// Output scale the next frame should be rendered at.
    fn scale(&self) -> f32 {
        1.0
    }
    fn show(&mut self, pixmap: &Pixmap, placement: &Placement) -> Result<()>;
    /// Take the overlay off the screen until the next `show`.
    fn hide(&mut self) -> Result<()>;
    /// Widest overlay that fits the monitor within the margins, in the pixels
    /// of [`Self::scale`].
    fn room(&mut self, placement: &Placement) -> Option<f32>;
    /// Handle pending events and keep the window on top. Call regularly.
    fn pump(&mut self) -> Result<()>;
    /// The window's pixels as the display server holds them, for screenshots.
    fn capture(&mut self) -> Result<Option<Pixmap>> {
        Ok(None)
    }
}

/// Layer-shell where the compositor has it, XWayland otherwise (GNOME).
pub fn create() -> Result<Box<dyn Overlay>> {
    Ok(match layer_shell::LayerOverlay::new() {
        Ok(layer) => Box::new(layer),
        Err(_) => Box::new(x11::X11Overlay::new()?),
    })
}

/// The monitor used when none is configured, as XWayland or X11 names it.
pub fn primary_monitor() -> Option<String> {
    x11::primary_monitor().ok().flatten()
}

/// Top-left corner of a `size` box inside a monitor, both as (x, y) offsets.
pub fn position(monitor: (i32, i32), size: (i32, i32), anchor: Anchor, margin: i32) -> (i32, i32) {
    use Anchor::*;
    let x = match anchor {
        TopLeft | Left | BottomLeft => margin,
        Top | Bottom => (monitor.0 - size.0) / 2,
        TopRight | Right | BottomRight => monitor.0 - size.0 - margin,
    };
    let y = match anchor {
        TopLeft | Top | TopRight => margin,
        Left | Right => (monitor.1 - size.1) / 2,
        BottomLeft | Bottom | BottomRight => monitor.1 - size.1 - margin,
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors() {
        let at = |a| position((1920, 1080), (200, 100), a, 16);
        assert_eq!(at(Anchor::TopLeft), (16, 16));
        assert_eq!(at(Anchor::BottomRight), (1704, 964));
        assert_eq!(at(Anchor::Top), (860, 16));
        assert_eq!(at(Anchor::Left), (16, 490));
    }
}
