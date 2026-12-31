//! Options of the selected row. Row selection comes in M3b, so this shows the
//! FPS options, which are also what it shows with nothing selected.

use relm4::gtk::{self, prelude::*};

use super::{label, row, tile};
use crate::config::Config;
use crate::render::parse_color;

pub fn swatch(color: &str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(16)
        .content_height(16)
        .valign(gtk::Align::Center)
        .build();
    area.update_property(&[gtk::accessible::Property::Label(color)]);
    let c = parse_color(color);
    area.set_draw_func(move |_, cr, w, h| {
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
        cr.arc(
            f64::from(w) / 2.0,
            f64::from(h) / 2.0,
            f64::from(w.min(h)) / 2.0,
            0.0,
            std::f64::consts::TAU,
        );
        // A failed fill only leaves the swatch empty.
        let _ = cr.fill();
    });
    area
}

pub fn build(config: &Config) -> gtk::Box {
    let tile = tile("FPS");
    let style = &config.style;
    for (name, below, color) in [
        ("Warn below", style.warn_below, &style.warn_color),
        ("Critical below", style.bad_below, &style.bad_color),
    ] {
        let value = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let number = label(&format!("{below:.0}"), "secondary");
        number.add_css_class("value");
        value.append(&number);
        value.append(&swatch(color));
        tile.append(&row(name, &value));
    }
    for note in [
        "Displayed FPS: frames that reach the screen. Above the monitor's refresh rate the game renders more.",
        "The graph shows the gaps between frames as the compositor recorded them, including its jitter.",
    ] {
        let note = label(note, "secondary");
        note.set_margin_top(8);
        tile.append(&note);
    }
    tile
}
