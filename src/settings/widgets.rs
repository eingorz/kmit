//! Small widgets shared by the parts of the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::ComponentSender;
use relm4::gtk::{self, prelude::*};

use super::{Msg, Settings};
use crate::config::Config;
use crate::render::parse_color;

pub type Sender = ComponentSender<Settings>;

/// Set while the controls are being brought up to date with the settings, so
/// that their change signals are not taken for the user's.
pub type Quiet = Rc<Cell<bool>>;

/// Colours offered without typing.
const PALETTE: [&str; 8] = [
    "#F2F2F2", "#FFFFFF", "#A1A1A1", "#D9D9D6", "#080808", "#000000", "#F5B544", "#FF6166",
];

pub fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

pub fn hbox(spacing: i32, class: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, spacing);
    if !class.is_empty() {
        row.add_css_class(class);
    }
    row
}

pub fn vbox(class: &str) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if !class.is_empty() {
        column.add_css_class(class);
    }
    column
}

pub fn spacer() -> gtk::Box {
    let spacer = hbox(0, "");
    spacer.set_hexpand(true);
    spacer
}

/// The name screen readers announce.
pub fn spoken(widget: &impl IsA<gtk::Widget>, text: &str) {
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(text)]);
}

/// One segment of a segmented control.
pub fn segment(control: &gtk::Box, content: &str, name: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::with_label(content);
    spoken(&button, name);
    control.append(&button);
    button
}

pub fn segmented(name: &str) -> gtk::Box {
    let control = hbox(0, "seg");
    control.set_valign(gtk::Align::Center);
    spoken(&control, name);
    control
}

/// A flat drop-down with its text on the right.
pub fn dropdown(names: &[&str], name: &str) -> gtk::DropDown {
    let list = gtk::DropDown::from_strings(names);
    list.add_css_class("flatlist");
    list.set_valign(gtk::Align::Center);
    spoken(&list, name);
    list
}

fn dot(color: Rc<RefCell<String>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(20)
        .content_height(20)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let c = parse_color(&color.borrow());
        rounded(cr, 0.5, 0.5, f64::from(w) - 1.0, f64::from(h) - 1.0, 5.0);
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
        // A failed draw only leaves the swatch empty.
        let _ = cr.fill_preserve();
        // An outline, so that a colour like the background is still visible.
        cr.set_source_rgb(0.333, 0.333, 0.333);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    });
    area
}

pub fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn is_hex(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// A colour swatch that opens a palette and a hex field.
pub struct Swatch {
    pub button: gtk::MenuButton,
    value: Rc<RefCell<String>>,
    area: gtk::DrawingArea,
    entry: gtk::Entry,
    name: &'static str,
}

impl Swatch {
    pub fn new(
        key: &'static str,
        name: &'static str,
        write: fn(&mut Config, String),
        quiet: &Quiet,
        sender: &Sender,
    ) -> Self {
        let value = Rc::new(RefCell::new(String::new()));
        let area = dot(value.clone());
        let button = gtk::MenuButton::new();
        button.set_child(Some(&area));
        button.add_css_class("swatch");
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some(name));

        let entry = gtk::Entry::builder().max_length(7).width_chars(8).build();
        spoken(&entry, "Hex colour");
        {
            let (sender, quiet) = (sender.clone(), quiet.clone());
            entry.connect_changed(move |e| {
                let text = e.text().to_uppercase();
                if !quiet.get() && is_hex(&text) {
                    sender.input(Msg::edit(key, move |c| write(c, text.clone())));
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
            spoken(&choice, hex);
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
        Self {
            button,
            value,
            area,
            entry,
            name,
        }
    }

    pub fn set(&self, hex: &str) {
        if *self.value.borrow() == hex {
            return;
        }
        hex.clone_into(&mut self.value.borrow_mut());
        if !self.entry.text().eq_ignore_ascii_case(hex) {
            self.entry.set_text(hex);
        }
        spoken(&self.button, &format!("{}, {hex}", self.name));
        self.area.queue_draw();
    }
}
