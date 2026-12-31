//! The list of everything the overlay can show, each with its live value and a
//! switch. Rows are dragged, or moved with Alt+Up/Down. Below it the graphics
//! card and the update interval.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk::{self, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Quiet, Sender, dropdown, hbox, label, spacer, spoken, vbox};
use crate::config::{Config, Item, Metric};
use crate::render::Data;

/// Height of a list row, as in the style sheet.
const ROW: f64 = 38.0;
const INTERVALS: [u64; 5] = [100, 250, 500, 1000, 2000];

fn name(item: Item) -> &'static str {
    match item {
        Item::Fps => "FPS",
        Item::Frametime => "Frametime",
        Item::Graph => "Frametime graph",
        Item::GpuUsage => "GPU load",
        Item::GpuTemp => "GPU temperature",
        Item::GpuPower => "GPU power",
        Item::CpuUsage => "CPU load",
        Item::CpuTemp => "CPU temperature",
        Item::Memory => "Memory",
        Item::AvgFps => "Average FPS",
        Item::Low1 => "1% low, approximate",
    }
}

fn note(item: Item) -> Option<&'static str> {
    Some(match item {
        Item::Fps => {
            "Frames that reach the screen. Above the monitor's refresh rate the game renders more."
        }
        Item::Graph => "Gaps between frames as the compositor recorded them, including its jitter.",
        Item::Memory => "VRAM and RAM in use",
        Item::Low1 => "Includes compositor jitter",
        _ => return None,
    })
}

fn value(item: Item, data: &Data) -> String {
    let s = &data.sensors;
    let whole = |v: Option<f32>, unit: &str| v.map_or("–".into(), |v| format!("{v:.0}{unit}"));
    let fps = |v: Option<f64>| v.map_or("–".into(), |v| format!("{v:.0}"));
    match item {
        Item::Fps => fps(data.reading.map(|r| r.fps)),
        Item::Frametime => data
            .reading
            .map_or("–".into(), |r| format!("{:.1} ms", r.frametime_ms)),
        Item::Graph => String::new(),
        Item::GpuUsage => whole(s.gpu_usage, " %"),
        Item::GpuTemp => whole(s.gpu_temp, " °C"),
        Item::GpuPower => whole(s.gpu_power, " W"),
        Item::CpuUsage => whole(s.cpu_usage, " %"),
        Item::CpuTemp => whole(s.cpu_temp, " °C"),
        Item::Memory => {
            let gib = |v: Option<f32>| v.map_or("–".into(), |v| format!("{v:.1}"));
            format!("{} / {} GB", gib(s.vram_gib), gib(s.ram_gib))
        }
        Item::AvgFps => fps(data.average_fps),
        Item::Low1 => fps(data.reading.map(|r| r.low_1pct_fps)),
    }
}

struct Row {
    item: Item,
    root: gtk::Box,
    value: gtk::Label,
    switch: gtk::Switch,
}

pub struct Metrics {
    pub cell: gtk::Box,
    list: gtk::Box,
    rows: Vec<Row>,
    /// The list's order as shown.
    order: Rc<RefCell<Vec<Item>>>,
    count: gtk::Label,
    gpu: Option<gtk::DropDown>,
    interval: gtk::DropDown,
    /// The intervals offered, with the file's own if it is another.
    intervals: Rc<RefCell<Vec<u64>>>,
}

impl Metrics {
    pub fn new(gpus: &[String], quiet: &Quiet, sender: &Sender) -> Self {
        let cell = vbox("metrics");
        let bar = hbox(12, "bar");
        bar.append(&label("Metrics", "heading"));
        bar.append(&spacer());
        let count = label("", "mono");
        count.add_css_class("dim");
        bar.append(&count);
        cell.append(&bar);

        let order = Rc::new(RefCell::new(Item::ALL.to_vec()));
        let list = vbox("list");
        spoken(&list, "Metrics. Alt with Up or Down moves one.");
        let rows = Item::ALL
            .map(|item| {
                let root = hbox(8, "metric");
                // The part that drags; the switch is outside it.
                let grip = hbox(8, "");
                grip.set_hexpand(true);
                grip.set_cursor_from_name(Some("grab"));
                let handle = label("⋮⋮", "handle");
                handle.set_tooltip_text(Some("Drag, or press Alt+Up or Down"));
                grip.append(&handle);
                let title = label(name(item), "name");
                title.set_hexpand(true);
                title.set_tooltip_text(note(item));
                grip.append(&title);
                root.append(&grip);
                let value = label("", "value");
                value.add_css_class("mono");
                root.append(&value);
                drag(&grip, &list, item, &order, sender);
                let switch = gtk::Switch::new();
                switch.set_valign(gtk::Align::Center);
                spoken(&switch, name(item));
                {
                    let (sender, quiet) = (sender.clone(), quiet.clone());
                    switch.connect_active_notify(move |s| {
                        if !quiet.get() {
                            sender.input(Msg::Switch(item, s.is_active()));
                        }
                    });
                }
                root.append(&switch);
                keys(&root, item, &order, sender);
                list.append(&root);
                Row {
                    item,
                    root,
                    value,
                    switch,
                }
            })
            .into_iter()
            .collect();
        cell.append(&list);

        let option = hbox(12, "option");
        option.add_css_class("first");
        option.append(&label("Graphics card", ""));
        option.append(&spacer());
        let gpu = if gpus.is_empty() {
            option.append(&label("None readable", ""));
            None
        } else {
            // The vendor's long prefix says nothing next to "Graphics card".
            let names: Vec<&str> = gpus
                .iter()
                .map(|name| name.trim_start_matches("NVIDIA GeForce "))
                .collect();
            let list = dropdown(&names, "Graphics card");
            let (sender, quiet) = (sender.clone(), quiet.clone());
            list.connect_selected_notify(move |d| {
                if !quiet.get() {
                    let gpu = d.selected() as usize;
                    sender.input(Msg::edit("gpu", move |c| c.gpu = gpu));
                }
            });
            option.append(&list);
            Some(list)
        };
        cell.append(&option);

        let option = hbox(12, "option");
        option.add_css_class("last");
        option.append(&label("Update every", ""));
        option.append(&spacer());
        let interval = dropdown(&[], "Update every");
        interval.add_css_class("mono");
        let intervals = Rc::new(RefCell::new(Vec::new()));
        {
            let (sender, quiet, intervals) = (sender.clone(), quiet.clone(), intervals.clone());
            interval.connect_selected_notify(move |d| {
                let chosen = intervals.borrow().get(d.selected() as usize).copied();
                if let Some(ms) = chosen
                    && !quiet.get()
                {
                    sender.input(Msg::edit("interval", move |c| c.interval_ms = ms));
                }
            });
        }
        option.append(&interval);
        cell.append(&option);

        Self {
            cell,
            list,
            rows,
            order,
            count,
            gpu,
            interval,
            intervals,
        }
    }

    pub fn sync(&mut self, config: &Config) {
        let entries = config.list();
        let order: Vec<Item> = entries.iter().map(|e| e.0).collect();
        if *self.order.borrow() != order {
            let mut above: Option<gtk::Box> = None;
            for item in &order {
                if let Some(row) = self.rows.iter().find(|r| r.item == *item) {
                    self.list.reorder_child_after(&row.root, above.as_ref());
                    above = Some(row.root.clone());
                }
            }
            *self.order.borrow_mut() = order;
        }
        let mut shown = 0;
        for (item, metrics) in &entries {
            let Some(row) = self.rows.iter().find(|r| r.item == *item) else {
                continue;
            };
            let on = !metrics.is_empty();
            shown += usize::from(on);
            row.switch.set_active(on);
            if on {
                row.root.remove_css_class("off");
            } else {
                row.root.add_css_class("off");
            }
        }
        self.count
            .set_label(&format!("{shown} of {}", Item::ALL.len()));

        if let Some(gpu) = &self.gpu {
            let last = gpu.model().map_or(0, |m| m.n_items().saturating_sub(1));
            gpu.set_selected((config.gpu as u32).min(last));
        }
        let mut intervals = INTERVALS.to_vec();
        if !intervals.contains(&config.interval_ms) {
            intervals.push(config.interval_ms);
            intervals.sort_unstable();
        }
        if *self.intervals.borrow() != intervals {
            let names: Vec<String> = intervals.iter().map(|ms| format!("{ms} ms")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.intervals.borrow_mut().clone_from(&intervals);
            self.interval.set_model(Some(&gtk::StringList::new(&names)));
        }
        let chosen = intervals.iter().position(|&ms| ms == config.interval_ms);
        self.interval.set_selected(chosen.unwrap_or(0) as u32);
    }

    pub fn values(&self, data: &Data, config: &Config) {
        let shown = config.shown();
        for row in &self.rows {
            let mut text = value(row.item, data);
            // A lone memory value is shown as what it is.
            if row.item == Item::Memory {
                let gib = |v: Option<f32>| v.map_or("–".into(), |v| format!("{v:.1} GB"));
                match (shown.contains(&Metric::Vram), shown.contains(&Metric::Ram)) {
                    (true, false) => text = gib(data.sensors.vram_gib),
                    (false, true) => text = gib(data.sensors.ram_gib),
                    _ => {}
                }
            }
            row.value.set_label(&text);
        }
    }
}

fn keys(row: &gtk::Box, item: Item, order: &Rc<RefCell<Vec<Item>>>, sender: &Sender) {
    let keys = gtk::EventControllerKey::new();
    // Before GTK moves the focus with the arrows.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (order, sender) = (order.clone(), sender.clone());
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if !modifiers.contains(gdk::ModifierType::ALT_MASK) {
            return glib::Propagation::Proceed;
        }
        let order = order.borrow();
        let Some(from) = order.iter().position(|&i| i == item) else {
            return glib::Propagation::Proceed;
        };
        let to = match key {
            gdk::Key::Up => from.saturating_sub(1),
            gdk::Key::Down => (from + 1).min(order.len() - 1),
            _ => return glib::Propagation::Proceed,
        };
        sender.input(Msg::Move {
            from,
            to,
            drag: false,
        });
        glib::Propagation::Stop
    });
    row.add_controller(keys);
}

fn drag(
    grip: &gtk::Box,
    list: &gtk::Box,
    item: Item,
    order: &Rc<RefCell<Vec<Item>>>,
    sender: &Sender,
) {
    let drag = gtk::GestureDrag::new();
    {
        let (list, order, sender) = (list.clone(), order.clone(), sender.clone());
        drag.connect_drag_update(move |gesture, _, dy| {
            // A small wobble is not a drag.
            if dy.abs() < 4.0 && gesture.offset().is_some_and(|o| o.1.abs() < 4.0) {
                return;
            }
            let (Some(grip), Some((x, y))) = (
                gesture.widget(),
                gesture.point(gesture.current_sequence().as_ref()),
            ) else {
                return;
            };
            // The pointer in the list, wherever the row is by now.
            let here = gtk::graphene::Point::new(x as f32, y as f32);
            let (Some(at), Some(top)) = (
                grip.compute_point(&list, &here),
                list.first_child()
                    .and_then(|c| c.compute_point(&list, &gtk::graphene::Point::zero())),
            ) else {
                return;
            };
            let Some(from) = order.borrow().iter().position(|&i| i == item) else {
                return;
            };
            let to = (f64::from(at.y() - top.y()) / ROW).floor();
            let to = (to.max(0.0) as usize).min(Item::ALL.len() - 1);
            if to != from {
                sender.input(Msg::Move {
                    from,
                    to,
                    drag: true,
                });
            }
        });
    }
    let sender = sender.clone();
    drag.connect_drag_end(move |_, _, _| sender.input(Msg::DragEnd));
    grip.add_controller(drag);
}
