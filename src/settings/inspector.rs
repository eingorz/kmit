//! Options of the selected row, or of the FPS when nothing is selected.

use relm4::gtk::{self, prelude::*};

use super::Msg;
use super::edit::Family;
use super::metric_name;
use super::widgets::{Sender, clear, color, label, named, row, slider};
use crate::config::{Config, Metric};

pub fn fill(
    tile: &gtk::Box,
    config: &Config,
    selected: Option<usize>,
    gpus: &[String],
    sender: &Sender,
) {
    let rows = config.active_rows();
    let Some(row) = selected.and_then(|i| rows.get(i)) else {
        clear(tile, "FPS");
        thresholds(tile, config, sender);
        let note = label(
            "Displayed FPS: frames that reach the screen. Above the monitor's refresh rate the game renders more.",
            "secondary",
        );
        tile.append(&note);
        tile.append(&label(
            "Click a row in the preview for its options.",
            "secondary",
        ));
        return;
    };
    let mut families: Vec<Family> = Vec::new();
    for &metric in row {
        let family = Family::of(metric);
        if !families.contains(&family) {
            families.push(family);
        }
    }
    // A row of memory values alone offers both; with a processor it is its part.
    if families.len() > 1 {
        families.retain(|&f| f != Family::Memory);
    }
    let title: Vec<&str> = families
        .iter()
        .map(|f| match f {
            Family::Fps => "FPS",
            Family::Graph => "Graph",
            Family::Gpu => "GPU",
            Family::Cpu => "CPU",
            Family::Memory => "Memory",
        })
        .collect();
    clear(tile, &title.join(" and "));

    let mut offered: Vec<Metric> = families.iter().flat_map(|f| f.metrics()).copied().collect();
    offered.extend(
        row.iter()
            .filter(|m| !offered.contains(m))
            .collect::<Vec<_>>(),
    );
    offered.sort_unstable();
    offered.dedup();
    offered.retain(|&m| m != Metric::Graph);
    // Two columns keep the tile short; the names then do without the family.
    let checks = gtk::Grid::builder()
        .row_spacing(4)
        .column_spacing(12)
        .build();
    for (i, metric) in offered.into_iter().enumerate() {
        let check = gtk::CheckButton::with_label(short_name(metric));
        check.set_active(row.contains(&metric));
        named(&check, &format!("metric-{metric:?}"), metric_name(metric));
        let sender = sender.clone();
        check.connect_toggled(move |c| sender.input(Msg::Show(metric, c.is_active())));
        checks.attach(&check, i as i32 % 2, i as i32 / 2, 1, 1);
    }
    tile.append(&checks);
    if families.contains(&Family::Graph) {
        graph(tile, config, sender);
    }
    if families.contains(&Family::Fps) {
        thresholds(tile, config, sender);
    }
    if families.contains(&Family::Gpu) {
        gpu(tile, config, gpus, sender);
    }
    let remove = gtk::Button::with_label("Remove row");
    remove.set_halign(gtk::Align::Start);
    remove.set_margin_top(8);
    named(&remove, "remove", "Remove row");
    let sender = sender.clone();
    remove.connect_clicked(move |_| sender.input(Msg::RemoveRow));
    tile.append(&remove);
}

/// Short enough for two columns; the tile's title says which processor.
fn short_name(metric: Metric) -> &'static str {
    match metric {
        Metric::Low1 => "1% low ≈",
        Metric::AvgFps => "Average",
        Metric::GpuUsage => "GPU load",
        Metric::GpuTemp => "GPU temp",
        Metric::GpuPower => "GPU power",
        Metric::CpuUsage => "CPU load",
        Metric::CpuTemp => "CPU temp",
        other => metric_name(other),
    }
}

fn thresholds(tile: &gtk::Box, config: &Config, sender: &Sender) {
    let style = &config.style;
    type Threshold<'a> = (
        &'static str,
        &'static str,
        f64,
        &'a str,
        fn(&mut Config, f64),
        fn(&mut Config, String),
    );
    let thresholds: [Threshold; 2] = [
        (
            "Warn below",
            "warn",
            style.warn_below,
            &style.warn_color,
            |c, v| c.style.warn_below = v,
            |c, v| c.style.warn_color = v,
        ),
        (
            "Critical below",
            "bad",
            style.bad_below,
            &style.bad_color,
            |c, v| c.style.bad_below = v,
            |c, v| c.style.bad_color = v,
        ),
    ];
    for (name, key, below, hex, write, write_color) in thresholds {
        let value = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let number = gtk::SpinButton::with_range(0.0, 1000.0, 5.0);
        number.set_value(below);
        number.set_width_chars(4);
        named(&number, key, &format!("{name} FPS"));
        let changes = sender.clone();
        number.connect_value_changed(move |n| {
            let v = n.value().round();
            changes.input(Msg::edit(key, move |c| write(c, v)));
        });
        value.append(&number);
        let color_key = if key == "warn" {
            "warn-color"
        } else {
            "bad-color"
        };
        value.append(&color(
            color_key,
            &format!("{name} colour"),
            hex,
            write_color,
            sender,
        ));
        tile.append(&row(name, &value));
    }
}

fn graph(tile: &gtk::Box, config: &Config, sender: &Sender) {
    let graph = &config.graph;
    slider(
        tile,
        "graph-seconds",
        "History",
        (1.0, 10.0, 1.0),
        graph.seconds.into(),
        |v| format!("{v:.0} s"),
        |c, v| c.graph.seconds = v as f32,
        sender,
    );
    slider(
        tile,
        "graph-height",
        "Height",
        (1.0, 6.0, 0.5),
        graph.height.into(),
        |v| format!("{v:.1} lines"),
        |c, v| c.graph.height = v as f32,
        sender,
    );
    slider(
        tile,
        "graph-range",
        "Top of the range",
        (0.0, 100.0, 5.0),
        graph.max_ms.into(),
        |v| {
            if v > 0.0 {
                format!("{v:.0} ms")
            } else {
                "automatic".into()
            }
        },
        |c, v| c.graph.max_ms = v as f32,
        sender,
    );
    tile.append(&label(
        "Gaps between frames as the compositor recorded them, including its jitter.",
        "secondary",
    ));
}

fn gpu(tile: &gtk::Box, config: &Config, gpus: &[String], sender: &Sender) {
    if gpus.is_empty() {
        tile.append(&label("No readable GPU was found.", "secondary"));
        return;
    }
    let names: Vec<&str> = gpus.iter().map(String::as_str).collect();
    let list = gtk::DropDown::from_strings(&names);
    list.set_selected(config.gpu.min(gpus.len() - 1) as u32);
    named(&list, "gpu", "Graphics card");
    let sender = sender.clone();
    list.connect_selected_notify(move |d| {
        let gpu = d.selected() as usize;
        sender.input(Msg::edit("gpu", move |c| c.gpu = gpu));
    });
    tile.append(&label("Graphics card", ""));
    tile.append(&list);
}
