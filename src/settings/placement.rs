//! Map of the monitors in their real layout, marking where the overlay sits.

use relm4::gtk::{self, gdk, prelude::*};

use super::{label, row, tile};
use crate::config::Config;
use crate::overlay::position;

pub fn build(config: &Config) -> gtk::Box {
    let tile = tile("Position");
    let monitors: Vec<(gdk::Rectangle, Option<String>)> = gdk::Display::default()
        .map(|d| {
            d.monitors()
                .iter::<gdk::Monitor>()
                .flatten()
                .map(|m| (m.geometry(), m.connector().map(Into::into)))
                .collect()
        })
        .unwrap_or_default();
    let placement = config.placement.clone();
    let chosen = monitors
        .iter()
        .position(|m| placement.monitor.is_some() && m.1 == placement.monitor)
        .unwrap_or(0);

    let map = gtk::DrawingArea::builder()
        .content_height(112)
        .vexpand(true)
        .build();
    map.update_property(&[gtk::accessible::Property::Label("Monitor map")]);
    map.set_draw_func(move |_, cr, width, height| {
        let Some(first) = monitors.first().map(|m| m.0) else {
            return;
        };
        let (mut x0, mut y0, mut x1, mut y1) = (first.x(), first.y(), first.x(), first.y());
        for (m, _) in &monitors {
            x0 = x0.min(m.x());
            y0 = y0.min(m.y());
            x1 = x1.max(m.x() + m.width());
            y1 = y1.max(m.y() + m.height());
        }
        let k = (f64::from(width) / f64::from(x1 - x0)).min(f64::from(height) / f64::from(y1 - y0));
        let left = (f64::from(width) - f64::from(x1 - x0) * k) / 2.0;
        for (i, (m, _)) in monitors.iter().enumerate() {
            let x = (left + f64::from(m.x() - x0) * k).round() + 1.5;
            let y = (f64::from(m.y() - y0) * k).round() + 0.5;
            let (w, h) = (
                (f64::from(m.width()) * k).round() - 3.0,
                (f64::from(m.height()) * k).round() - 1.0,
            );
            cr.set_line_width(1.0);
            // #8C9199
            cr.set_source_rgb(0.549, 0.569, 0.6);
            cr.rectangle(x, y, w, h);
            let _ = cr.stroke();
            if i == chosen {
                let size = (16, 10);
                let (dx, dy) = position((w as i32, h as i32), size, placement.anchor, 6);
                // Accent #8FB4D9.
                cr.set_source_rgb(0.561, 0.706, 0.851);
                cr.rectangle(
                    x + f64::from(dx),
                    y + f64::from(dy),
                    size.0.into(),
                    size.1.into(),
                );
                let _ = cr.fill();
            }
        }
    });
    tile.append(&map);
    let margin = label(&format!("{} px", config.placement.margin), "secondary");
    margin.add_css_class("value");
    tile.append(&row("Margin", &margin));
    tile
}
