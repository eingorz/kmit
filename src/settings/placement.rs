//! Map of the monitors in their real layout. A click on a corner or an edge of
//! one puts the overlay there; so do the arrow keys.

use std::rc::Rc;

use relm4::gtk::{self, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Sender, clear, label, named, row, slider};
use crate::config::{Anchor, Config};
use crate::overlay::{position, primary_monitor};

/// Anchors by their place in a 3×3 grid; the centre is not one.
const GRID: [[Option<Anchor>; 3]; 3] = [
    [
        Some(Anchor::TopLeft),
        Some(Anchor::Top),
        Some(Anchor::TopRight),
    ],
    [Some(Anchor::Left), None, Some(Anchor::Right)],
    [
        Some(Anchor::BottomLeft),
        Some(Anchor::Bottom),
        Some(Anchor::BottomRight),
    ],
];

fn anchor_name(anchor: Anchor) -> &'static str {
    match anchor {
        Anchor::TopLeft => "top left",
        Anchor::Top => "top",
        Anchor::TopRight => "top right",
        Anchor::Left => "left",
        Anchor::Right => "right",
        Anchor::BottomLeft => "bottom left",
        Anchor::Bottom => "bottom",
        Anchor::BottomRight => "bottom right",
    }
}

fn cell_of(anchor: Anchor) -> (usize, usize) {
    for (y, line) in GRID.iter().enumerate() {
        for (x, &cell) in line.iter().enumerate() {
            if cell == Some(anchor) {
                return (x, y);
            }
        }
    }
    (0, 0)
}

/// The anchor one arrow key away; the centre is stepped over.
fn step(anchor: Anchor, (dx, dy): (i32, i32)) -> Anchor {
    let (x, y) = cell_of(anchor);
    let move_by = |v: usize, d: i32| (v as i32 + d).clamp(0, 2) as usize;
    let (mut nx, mut ny) = (move_by(x, dx), move_by(y, dy));
    if GRID[ny][nx].is_none() {
        (nx, ny) = (move_by(nx, dx), move_by(ny, dy));
    }
    GRID[ny][nx].unwrap_or(anchor)
}

/// (x, y, width, height) on the map of each monitor.
fn layout(monitors: &[gdk::Rectangle], width: f64, height: f64) -> Vec<(f64, f64, f64, f64)> {
    let x0 = monitors.iter().map(|m| m.x()).min().unwrap_or(0);
    let y0 = monitors.iter().map(|m| m.y()).min().unwrap_or(0);
    let x1 = monitors
        .iter()
        .map(|m| m.x() + m.width())
        .max()
        .unwrap_or(1);
    let y1 = monitors
        .iter()
        .map(|m| m.y() + m.height())
        .max()
        .unwrap_or(1);
    let k = (width / f64::from(x1 - x0)).min(height / f64::from(y1 - y0));
    let left = (width - f64::from(x1 - x0) * k) / 2.0;
    monitors
        .iter()
        .map(|m| {
            (
                (left + f64::from(m.x() - x0) * k).round() + 1.5,
                (f64::from(m.y() - y0) * k).round() + 0.5,
                (f64::from(m.width()) * k).round() - 3.0,
                (f64::from(m.height()) * k).round() - 1.0,
            )
        })
        .collect()
}

pub fn fill(tile: &gtk::Box, config: &Config, sender: &Sender) {
    clear(tile, "Position");
    let (geometry, names): (Vec<gdk::Rectangle>, Vec<Option<String>>) = gdk::Display::default()
        .map(|d| {
            d.monitors()
                .iter::<gdk::Monitor>()
                .flatten()
                .map(|m| (m.geometry(), m.connector().map(Into::into)))
                .unzip()
        })
        .unwrap_or_default();
    let placement = config.placement.clone();
    // Where the overlay goes: the named monitor, else the primary one.
    let wanted = placement.monitor.clone().or_else(primary_monitor);
    let chosen = names.iter().position(|n| *n == wanted).unwrap_or(0);
    let geometry = Rc::new(geometry);

    let map = gtk::DrawingArea::builder()
        .content_height(112)
        .vexpand(true)
        .focusable(true)
        .build();
    map.add_css_class("map");
    let at = names
        .get(chosen)
        .and_then(Option::as_deref)
        .unwrap_or("the monitor");
    named(
        &map,
        "map",
        &format!(
            "Monitor map: {} of {at}. Arrow keys move the overlay.",
            anchor_name(placement.anchor)
        ),
    );
    {
        let geometry = geometry.clone();
        map.set_draw_func(move |_, cr, width, height| {
            let boxes = layout(&geometry, width.into(), height.into());
            for (i, &(x, y, w, h)) in boxes.iter().enumerate() {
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
    }
    let click = gtk::GestureClick::new();
    {
        let (geometry, names, sender) = (geometry.clone(), names.clone(), sender.clone());
        click.connect_pressed(move |gesture, _, px, py| {
            let Some(map) = gesture.widget() else { return };
            map.grab_focus();
            let boxes = layout(&geometry, map.width().into(), map.height().into());
            for (&(x, y, w, h), name) in boxes.iter().zip(&names) {
                if px < x || px >= x + w || py < y || py >= y + h {
                    continue;
                }
                let third = |v: f64, size: f64| ((v / size * 3.0) as usize).min(2);
                let anchor = GRID[third(py - y, h)][third(px - x, w)];
                let monitor = name.clone();
                sender.input(Msg::Place(monitor, anchor));
            }
        });
    }
    map.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    {
        let sender = sender.clone();
        let anchor = config.placement.anchor;
        let monitor = config.placement.monitor.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let direction = match key {
                gdk::Key::Left => (-1, 0),
                gdk::Key::Right => (1, 0),
                gdk::Key::Up => (0, -1),
                gdk::Key::Down => (0, 1),
                _ => return glib::Propagation::Proceed,
            };
            sender.input(Msg::Place(monitor.clone(), Some(step(anchor, direction))));
            glib::Propagation::Stop
        });
    }
    map.add_controller(keys);
    tile.append(&map);

    if names.len() > 1 {
        let shown: Vec<&str> = names
            .iter()
            .map(|n| n.as_deref().unwrap_or("Unnamed"))
            .collect();
        let list = gtk::DropDown::from_strings(&shown);
        list.set_selected(chosen as u32);
        named(&list, "monitor", "Monitor");
        let (names, sender) = (names.clone(), sender.clone());
        list.connect_selected_notify(move |d| {
            if let Some(name) = names.get(d.selected() as usize) {
                sender.input(Msg::Place(name.clone(), None));
            }
        });
        tile.append(&row("Monitor", &list));
    } else if let Some(Some(name)) = names.first() {
        tile.append(&row("Monitor", &label(name, "secondary")));
    }
    slider(
        tile,
        "margin",
        "Margin",
        (0.0, 200.0, 1.0),
        config.placement.margin.into(),
        |v| format!("{v:.0} px"),
        |c, v| c.placement.margin = v as i32,
        sender,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_walk_the_edges() {
        assert_eq!(step(Anchor::TopLeft, (1, 0)), Anchor::Top);
        assert_eq!(step(Anchor::Left, (1, 0)), Anchor::Right);
        assert_eq!(step(Anchor::Top, (0, 1)), Anchor::Bottom);
        assert_eq!(step(Anchor::TopLeft, (-1, 0)), Anchor::TopLeft);
    }
}
