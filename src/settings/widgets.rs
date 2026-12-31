//! Small widgets shared by the tiles. Controls carry a `k-` name, by which
//! keyboard focus is found again after a tile is rebuilt.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::ComponentSender;
use relm4::gtk::{self, prelude::*};

use super::{Msg, Settings};
use crate::config::Config;
use crate::render::parse_color;

pub type Sender = ComponentSender<Settings>;

/// Colours offered without typing.
const PALETTE: [&str; 8] = [
    "#E8E9EB", "#FFFFFF", "#0A0B0D", "#8FB4D9", "#9BC58F", "#E0B465", "#E5736B", "#C9A0DC",
];

pub fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(28)
        .build();
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

pub fn tile() -> gtk::Box {
    let tile = gtk::Box::new(gtk::Orientation::Vertical, 8);
    tile.add_css_class("tile");
    tile
}

/// Empty a tile and give it its title again.
pub fn clear(tile: &gtk::Box, title: &str) {
    while let Some(child) = tile.first_child() {
        tile.remove(&child);
    }
    if !title.is_empty() {
        tile.append(&label(title, "tile-title"));
    }
}

pub fn named(widget: &impl IsA<gtk::Widget>, name: &str, spoken: &str) {
    widget.set_widget_name(&format!("k-{name}"));
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(spoken)]);
}

/// A name on the left, a widget on the right.
pub fn row(name: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let name = label(name, "");
    name.set_hexpand(true);
    row.append(&name);
    row.append(widget);
    row
}

/// A labelled slider with its value beside the name.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    tile: &gtk::Box,
    key: &'static str,
    name: &str,
    (min, max, step): (f64, f64, f64),
    value: f64,
    show: fn(f64) -> String,
    write: fn(&mut Config, f64),
    sender: &Sender,
) {
    let readout = label(&show(value), "secondary");
    readout.add_css_class("value");
    tile.append(&row(name, &readout));
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_value(value);
    // `set_value` does not round, but the keys and the pointer do.
    scale.set_round_digits(if step < 1.0 { 1 } else { 0 });
    named(&scale, key, name);
    let sender = sender.clone();
    scale.connect_value_changed(move |s| {
        let value = (s.value() / step).round() * step;
        readout.set_label(&show(value));
        sender.input(Msg::edit(key, move |c| write(c, value)));
    });
    tile.append(&scale);
}

fn dot(color: Rc<RefCell<String>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(16)
        .content_height(16)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let c = parse_color(&color.borrow());
        let (x, y) = (f64::from(w) / 2.0, f64::from(h) / 2.0);
        cr.arc(x, y, x.min(y) - 0.5, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
        // A failed draw only leaves the swatch empty.
        let _ = cr.fill_preserve();
        // An outline, so that a colour like the background is still visible.
        cr.set_source_rgb(0.357, 0.376, 0.408);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    });
    area
}

fn is_hex(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// A colour swatch that opens a palette and a hex field.
pub fn color(
    key: &'static str,
    name: &str,
    current: &str,
    write: fn(&mut Config, String),
    sender: &Sender,
) -> gtk::MenuButton {
    let value = Rc::new(RefCell::new(current.to_owned()));
    let swatch = dot(value.clone());
    let button = gtk::MenuButton::new();
    button.set_child(Some(&swatch));
    button.add_css_class("swatch");
    button.set_tooltip_text(Some(name));
    named(&button, key, &format!("{name}, {current}"));

    let entry = gtk::Entry::builder()
        .text(current)
        .max_length(7)
        .width_chars(8)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label("Hex colour")]);
    let apply: Rc<dyn Fn(String)> = {
        let (sender, swatch) = (sender.clone(), swatch.clone());
        Rc::new(move |hex: String| {
            value.replace(hex.clone());
            swatch.queue_draw();
            sender.input(Msg::edit(key, move |c| write(c, hex.clone())));
        })
    };
    {
        let apply = apply.clone();
        entry.connect_changed(move |e| {
            let text = e.text().to_uppercase();
            if is_hex(&text) {
                apply(text);
            }
        });
    }
    let grid = gtk::Grid::builder()
        .row_spacing(4)
        .column_spacing(4)
        .build();
    let popover = gtk::Popover::new();
    for (i, hex) in PALETTE.into_iter().enumerate() {
        let choice = gtk::Button::new();
        choice.set_child(Some(&dot(Rc::new(RefCell::new(hex.to_owned())))));
        choice.add_css_class("swatch");
        choice.update_property(&[gtk::accessible::Property::Label(hex)]);
        let (entry, popover) = (entry.clone(), popover.downgrade());
        choice.connect_clicked(move |_| {
            entry.set_text(hex);
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        grid.attach(&choice, i as i32 % 4, i as i32 / 4, 1, 1);
    }
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&grid);
    content.append(&entry);
    popover.set_child(Some(&content));
    button.set_popover(Some(&popover));
    button
}
