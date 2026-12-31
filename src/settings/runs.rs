//! The third row of the window: the last runs, and how to bind the commands to
//! keys. Kmit does not touch the system's shortcuts itself.

use std::time::SystemTime;

use relm4::gtk::{self, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Quiet, Sender, hbox, label, segment, segmented, spacer, spoken, vbox};
use crate::config::{Config, ToggleWindow};
use crate::state::{self, Run};

pub struct History {
    pub cell: gtk::Box,
    notify: gtk::Switch,
    clear: gtk::Button,
    table: gtk::Grid,
    empty: gtk::Label,
    /// The file's time when it was last read.
    read: Option<Option<SystemTime>>,
}

impl History {
    pub fn new(quiet: &Quiet, sender: &Sender) -> Self {
        let cell = vbox("cell");
        cell.set_hexpand(true);
        let head = hbox(10, "cellhead");
        head.append(&label("Runs", "heading"));
        head.append(&spacer());
        head.append(&label("Notify when a run ends", "dim"));
        let notify = gtk::Switch::new();
        notify.set_valign(gtk::Align::Center);
        spoken(&notify, "Notify when a run ends");
        {
            let (sender, quiet) = (sender.clone(), quiet.clone());
            notify.connect_active_notify(move |switch| {
                if !quiet.get() {
                    let on = switch.is_active();
                    sender.input(Msg::edit("", move |c| c.notify = on));
                }
            });
        }
        head.append(&notify);
        let clear = gtk::Button::with_label("Clear");
        clear.add_css_class("plain");
        clear.set_valign(gtk::Align::Center);
        spoken(&clear, "Clear the runs");
        {
            let sender = sender.clone();
            clear.connect_clicked(move |_| sender.input(Msg::ClearRuns));
        }
        head.append(&clear);
        cell.append(&head);

        let table = gtk::Grid::builder()
            .column_spacing(16)
            .row_spacing(6)
            .build();
        table.add_css_class("runs");
        cell.append(&table);
        let empty = label("No runs yet. Runs under 30 s are not kept.", "note");
        empty.set_wrap(true);
        cell.append(&empty);

        Self {
            cell,
            notify,
            clear,
            table,
            empty,
            read: None,
        }
    }

    pub fn sync(&self, config: &Config) {
        self.notify.set_active(config.notify);
    }

    /// Read the runs again if they changed.
    pub fn refresh(&mut self) {
        let changed = state::runs_changed();
        if self.read != Some(changed) {
            self.read = Some(changed);
            self.fill(&state::runs());
        }
    }

    fn fill(&self, runs: &[Run]) {
        while let Some(child) = self.table.first_child() {
            self.table.remove(&child);
        }
        self.table.set_visible(!runs.is_empty());
        self.empty.set_visible(runs.is_empty());
        self.clear.set_sensitive(!runs.is_empty());
        if runs.is_empty() {
            return;
        }
        let cell = |text: &str, class: &str, column: i32, row: i32| {
            let cell = label(text, class);
            // The numbers are aligned on the right.
            if column > 0 {
                cell.set_xalign(1.0);
                cell.set_hexpand(true);
            }
            self.table.attach(&cell, column, row, 1, 1);
        };
        for (column, title) in ["Ended", "Length", "Avg FPS", "Time under"]
            .iter()
            .enumerate()
        {
            cell(title, "columnname", column as i32, 0);
        }
        for (row, run) in (1..).zip(runs.iter().rev()) {
            let under = if run.limit > 0.0 {
                format!("{} < {:.0}", state::percent(run.under), run.limit)
            } else {
                "–".into()
            };
            cell(&date(run.ended), "mono", 0, row);
            cell(&state::duration(run.seconds), "mono", 1, row);
            cell(&format!("{:.0}", run.fps), "mono", 2, row);
            cell(&under, "mono", 3, row);
        }
    }
}

/// Local time, with the month in English whatever the locale.
fn date(seconds: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Ok(date) = glib::DateTime::from_unix_local(seconds as i64) else {
        return "–".into();
    };
    format!(
        "{} {} {:02}:{:02}",
        date.day_of_month(),
        MONTHS[(date.month() - 1).clamp(0, 11) as usize],
        date.hour(),
        date.minute()
    )
}

/// The name to type in a shortcut: `kmit` if that runs this program.
fn program() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return "kmit".into();
    };
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("kmit"))
            .find(|p| p.is_file())
    });
    let same = found.is_some_and(|p| p.canonicalize().is_ok_and(|p| p == exe));
    if same {
        return "kmit".into();
    }
    let exe = exe.display().to_string();
    if exe.contains(' ') {
        format!("\"{exe}\"")
    } else {
        exe
    }
}

/// The commands, and which window the first of them measures.
pub fn shortcuts(quiet: &Quiet, sender: &Sender) -> (gtk::Box, [gtk::ToggleButton; 2]) {
    let cell = vbox("cell");
    cell.add_css_class("shortcuts");
    cell.append(&label("Shortcuts", "heading"));
    let help = label(
        "Add these as custom shortcuts in your system's keyboard settings.",
        "note",
    );
    help.set_wrap(true);
    help.set_max_width_chars(36);
    cell.append(&help);
    cell.append(&label("kmit toggle measures", "commandname"));
    let control = segmented("Window the shortcut measures");
    control.set_halign(gtk::Align::Start);
    control.add_css_class("choice");
    let choices = [
        (ToggleWindow::Focused, "Focused window"),
        (ToggleWindow::Ask, "Ask every time"),
    ]
    .map(|(choice, name)| {
        let button = segment(&control, name, name);
        let (sender, quiet) = (sender.clone(), quiet.clone());
        button.connect_clicked(move |_| {
            if !quiet.get() {
                sender.input(Msg::edit("", move |c| c.toggle_window = choice));
            }
        });
        button
    });
    cell.append(&control);
    let note = label(
        "The focused window works on GNOME only for now; elsewhere the system asks.",
        "note",
    );
    note.set_wrap(true);
    note.set_max_width_chars(36);
    cell.append(&note);
    let program = program();
    for (name, argument) in [
        ("Start, hide or show", "toggle"),
        ("Set the baseline", "compare"),
        ("Clear the baseline", "compare clear"),
    ] {
        let command = format!("{program} {argument}");
        cell.append(&label(name, "commandname"));
        let line = hbox(10, "field");
        let text = label(&command, "mono");
        text.add_css_class("command");
        text.set_selectable(true);
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        text.set_max_width_chars(30);
        text.set_hexpand(true);
        line.append(&text);
        let copy = gtk::Button::with_label("Copy");
        copy.add_css_class("plain");
        copy.set_valign(gtk::Align::Center);
        spoken(&copy, &format!("Copy the command: {name}"));
        copy.connect_clicked(move |button| {
            if let Some(display) = gdk::Display::default() {
                display.clipboard().set_text(&command);
                button.set_label("Copied");
                let button = button.clone();
                glib::timeout_add_seconds_local_once(2, move || button.set_label("Copy"));
            }
        });
        line.append(&copy);
        cell.append(&line);
    }
    (cell, choices)
}
