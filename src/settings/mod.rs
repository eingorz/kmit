//! `kmit settings`: one surface divided by lines. Every change is written to the
//! config file at once, where a running overlay picks it up.

mod edit;
mod metrics;
mod runs;
mod stage;
mod thresholds;
mod widgets;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use relm4::gtk::{self, gdk, gio, glib, pango, prelude::*};
use relm4::{ComponentParts, RelmApp, SimpleComponent};

use crate::config::{self, Anchor, Backdrop, Config, DEFAULT_FONT, Item, Preset, ToggleWindow};
use crate::{ipc, state};
use widgets::{
    Quiet, Sender, Swatch, dropdown, hbox, label, segment, segmented, spacer, spoken, vbox,
};

/// Below this window width everything stacks in one column.
const NARROW: i32 = 822;
const FONTS: [(&str, &[u8]); 2] = [
    ("Geist", include_bytes!("../../assets/fonts/Geist.ttf")),
    (
        "GeistMono",
        include_bytes!("../../assets/fonts/GeistMono.ttf"),
    ),
];

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Save a picture of the window and quit.
    pub screenshot: Option<PathBuf>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub config: Option<PathBuf>,
}

pub fn run(options: Options) -> Result<()> {
    let id = if options.screenshot.is_some() {
        "dev.kmit.SettingsShot"
    } else {
        "dev.kmit.Settings"
    };
    RelmApp::new(id)
        .with_args(Vec::new())
        .run::<Settings>(options);
    Ok(())
}

type Change = Box<dyn Fn(&mut Config)>;

pub enum Msg {
    /// A change of one setting; the name groups undo steps.
    Edit(&'static str, Change),
    Preset(Preset),
    Switch(Item, bool),
    Move {
        from: usize,
        to: usize,
        drag: bool,
    },
    DragEnd,
    Place(Option<String>, Option<Anchor>),
    Anchor(Anchor),
    Step(Anchor, (i32, i32)),
    Backdrop(Backdrop),
    Image(PathBuf),
    Monitors,
    Narrow(bool),
    /// Pick a window, or stop measuring it.
    Pick,
    Undo,
    Tick,
    /// Stacked lines or a bar.
    Bar(bool),
    ClearRuns,
}

impl Msg {
    fn edit(key: &'static str, change: impl Fn(&mut Config) + 'static) -> Self {
        Self::Edit(key, Box::new(change))
    }
}

impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edit(key, _) => write!(f, "Edit({key})"),
            _ => f.write_str("Msg"),
        }
    }
}

/// A slider with its value, for one number of the config.
struct Slider {
    scale: gtk::Scale,
    readout: gtk::Label,
    /// The usual range; it grows to take a value the file has.
    range: (f64, f64),
    unit: &'static str,
    read: fn(&Config) -> f64,
}

struct Appearance {
    /// Stacked and bar.
    layout: [gtk::ToggleButton; 2],
    sliders: Vec<Slider>,
    fonts: Vec<String>,
    font: gtk::DropDown,
    text: Swatch,
    background: Swatch,
}

pub struct Settings {
    config: Config,
    path: PathBuf,
    /// The file could not be read; it is copied aside before the first write.
    broken: bool,
    history: edit::History,
    /// What a running measurement last reported.
    status: Option<String>,
    live: bool,
    quiet: Quiet,
    stage: stage::Stage,
    metrics: metrics::Metrics,
    appearance: Appearance,
    thresholds: thresholds::Thresholds,
    runs: runs::History,
    /// The focused window and the picker.
    toggle_window: [gtk::ToggleButton; 2],
    window: gtk::Window,
    presets: [(Preset, gtk::ToggleButton); 5],
    undo: gtk::Button,
    pick: gtk::Button,
    /// The `kmit run` started from here, until it ends.
    child: Option<std::process::Child>,
    notice: gtk::Label,
    /// The rows that turn from side by side to stacked.
    halves: [gtk::Box; 3],
}

impl SimpleComponent for Settings {
    type Init = Options;
    type Input = Msg;
    type Output = ();
    type Root = gtk::Window;
    type Widgets = ();

    fn init_root() -> Self::Root {
        gtk::Window::builder().title("Kmit").build()
    }

    fn init(options: Options, window: gtk::Window, sender: Sender) -> ComponentParts<Self> {
        load_look(&window);
        let path = options.config.clone().unwrap_or_else(config::default_path);
        let notice = label("", "notice");
        notice.set_wrap(true);
        notice.set_visible(false);
        let (config, broken) = match Config::load(&path) {
            Ok(config) => (config, false),
            Err(e) => {
                eprintln!("kmit: {e:#}");
                notice.set_label(
                    "The config file cannot be read, so the defaults are shown. \
                     A change keeps the old file as config.toml.bak and writes a new one.",
                );
                notice.set_visible(true);
                (Config::default(), true)
            }
        };
        let width = options.width.unwrap_or(1080);
        window.set_default_size(width, options.height.unwrap_or(916));
        let (bar, presets, undo, pick) = header(&sender);
        window.set_titlebar(Some(&bar));

        let quiet = Quiet::default();
        let stage = stage::Stage::new(&sender);
        let metrics = metrics::Metrics::new(&stage.sensors.gpu_names(), &quiet, &sender);
        let (cell, appearance) = appearance(&window, &config, &quiet, &sender);
        let thresholds = thresholds::Thresholds::new(&quiet, &sender);

        // The right column keeps its width; the rows expand inside it.
        metrics.cell.set_hexpand(false);
        thresholds.cell.set_hexpand(false);
        let runs = runs::History::new(&quiet, &sender);
        let (shortcuts_cell, toggle_window) = runs::shortcuts(&quiet, &sender);
        shortcuts_cell.set_hexpand(false);
        let column = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        column.add_widget(&shortcuts_cell);
        column.add_widget(&metrics.cell);
        column.add_widget(&thresholds.cell);

        let top = hbox(0, "top");
        top.append(&stage.cell);
        top.append(&metrics.cell);
        let low = hbox(0, "low");
        low.append(&cell);
        low.append(&thresholds.cell);
        let last = hbox(0, "low");
        last.append(&runs.cell);
        last.append(&shortcuts_cell);
        let page = vbox("page");
        page.append(&notice);
        page.append(&top);
        page.append(&low);
        page.append(&last);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .child(&page)
            .build();
        window.set_child(Some(&scroll));
        shortcuts(&window, &sender);
        say_when_focused(&window);
        watch_width(&window, &sender);
        if let Some(display) = gdk::Display::default() {
            let sender = sender.clone();
            display
                .monitors()
                .connect_items_changed(move |_, _, _, _| sender.input(Msg::Monitors));
        }

        let mut model = Settings {
            config,
            path,
            broken,
            history: edit::History::default(),
            status: None,
            live: false,
            quiet,
            stage,
            metrics,
            appearance,
            thresholds,
            runs,
            toggle_window,
            window: window.clone(),
            presets,
            undo,
            pick,
            child: None,
            notice,
            halves: [top, low, last],
        };
        model.arrange(width < NARROW);
        model.tick();
        model.sync();

        let ticker = sender.clone();
        glib::timeout_add_local(Duration::from_millis(500), move || {
            ticker.input(Msg::Tick);
            glib::ControlFlow::Continue
        });
        if let Some(path) = options.screenshot {
            let window = window.clone();
            let mut attempts = 0;
            // The window may not have drawn a frame yet; try a few times.
            glib::timeout_add_local(Duration::from_millis(900), move || {
                attempts += 1;
                match screenshot(&window, &path) {
                    Err(_) if attempts < 10 => return glib::ControlFlow::Continue,
                    Err(e) => eprintln!("kmit: {e:#}"),
                    Ok(()) => {}
                }
                window.close();
                glib::ControlFlow::Break
            });
        }
        ComponentParts { model, widgets: () }
    }

    fn update(&mut self, msg: Msg, sender: Sender) {
        let before = self.config.clone();
        let mut key = "";
        match msg {
            Msg::Tick => {
                self.tick();
                return;
            }
            Msg::Edit(name, change) => {
                key = name;
                change(&mut self.config);
            }
            Msg::Preset(preset) => self.config.preset = preset,
            Msg::Switch(item, on) => edit::switch(&mut self.config, item, on),
            Msg::Move { from, to, drag } => {
                key = if drag { "drag" } else { "" };
                edit::move_item(&mut self.config, from, to);
            }
            Msg::DragEnd => self.history.seal(),
            Msg::Place(monitor, anchor) => {
                self.config.placement.monitor = monitor;
                if let Some(anchor) = anchor {
                    self.config.placement.anchor = anchor;
                }
            }
            Msg::Anchor(anchor) => self.config.placement.anchor = anchor,
            Msg::Step(from, direction) => {
                self.config.placement.anchor = self.stage.step(from, direction);
            }
            Msg::Backdrop(backdrop) => {
                // Choosing the picture backdrop again picks another picture.
                if backdrop == Backdrop::Image
                    && (self.config.preview.image.is_none()
                        || self.config.preview.backdrop == Backdrop::Image)
                {
                    self.pick_image(&sender);
                } else {
                    self.config.preview.backdrop = backdrop;
                }
            }
            Msg::Image(path) => {
                self.config.preview.image = Some(path);
                self.config.preview.backdrop = Backdrop::Image;
            }
            Msg::Monitors => self.stage.find_monitors(&sender),
            Msg::Narrow(narrow) => self.arrange(narrow),
            Msg::Pick => {
                self.pick_or_stop();
                return;
            }
            Msg::Bar(bar) => edit::set_bar(&mut self.config, bar),
            Msg::ClearRuns => {
                if let Err(e) = state::clear_runs() {
                    self.say(&format!("Cannot clear the runs: {e:#}"));
                }
                self.runs.refresh();
                return;
            }
            Msg::Undo => {
                if let Some(previous) = self.history.undo() {
                    self.config = previous;
                    self.save();
                }
                self.sync();
                return;
            }
        }
        if self.config != before {
            self.history.record(before, key, Instant::now());
            self.save();
        }
        self.sync();
    }
}

impl Settings {
    /// Bring every control and the preview up to date with the config.
    fn sync(&mut self) {
        self.quiet.set(true);
        for (preset, button) in &self.presets {
            button.set_active(*preset == self.config.preset);
        }
        self.undo.set_sensitive(!self.history.is_empty());
        self.metrics.sync(&self.config);
        self.appearance.sync(&self.config);
        self.thresholds.sync(&self.config);
        self.runs.sync(&self.config);
        let ask = self.config.toggle_window == ToggleWindow::Ask;
        self.toggle_window[0].set_active(!ask);
        self.toggle_window[1].set_active(ask);
        self.quiet.set(false);
        self.redraw();
    }

    fn redraw(&mut self) {
        self.stage.draw(&self.config, self.live);
        self.metrics.values(&self.stage.data, &self.config);
        self.thresholds
            .show_fps(self.stage.data.reading.map(|r| r.fps));
    }

    /// Read the sensors and ask a running measurement.
    fn tick(&mut self) {
        // Reaped here. A cancelled picker exits successfully and changes nothing.
        if let Some(Ok(Some(status))) = self.child.as_mut().map(std::process::Child::try_wait) {
            self.child = None;
            if !status.success() {
                self.say("Measuring could not start. Run `kmit` in a terminal to see why.");
            }
        }
        self.runs.refresh();
        // Sample values stay unless something is measured.
        self.stage.data = stage::sample();
        self.stage.data.sensors = self.stage.sensors.sample(self.config.gpu);
        self.status = ipc::status();
        self.live = self
            .status
            .as_deref()
            .is_some_and(|s| stage::measured(&mut self.stage.data, s));
        let picking = self.status.as_deref() == Some(ipc::PICKING);
        let measuring = self.status.is_some() && !picking;
        self.pick
            .set_label(if measuring { "Stop" } else { "Pick window" });
        self.pick.set_sensitive(!picking);
        self.redraw();
    }

    /// The same processes as `kmit` and `kmit stop`.
    fn pick_or_stop(&mut self) {
        if self.status.as_deref().is_some_and(|s| s != ipc::PICKING) {
            if let Err(e) = ipc::stop() {
                self.say(&format!("Cannot stop: {e:#}"));
            }
            self.tick();
            return;
        }
        let child = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .arg("run")
                .arg("--config")
                .arg(&self.path)
                .spawn()
        });
        match child {
            Ok(child) => {
                self.notice.set_visible(false);
                self.pick.set_sensitive(false);
                self.child = Some(child);
            }
            Err(e) => self.say(&format!("Cannot start measuring: {e}")),
        }
    }

    fn arrange(&mut self, narrow: bool) {
        let orientation = if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        };
        for half in &self.halves {
            half.set_orientation(orientation);
        }
        if narrow {
            self.window.add_css_class("narrow");
        } else {
            self.window.remove_css_class("narrow");
        }
        // Stacked, both take the whole width.
        self.metrics.cell.set_hexpand(narrow);
        self.thresholds.cell.set_hexpand(narrow);
        self.stage.set_narrow(narrow);
        self.redraw();
    }

    fn save(&mut self) {
        if self.broken {
            if let Err(e) = std::fs::copy(&self.path, self.path.with_extension("toml.bak")) {
                self.say(&format!("Not saved: the old file cannot be copied ({e})."));
                return;
            }
            self.broken = false;
        }
        match self.config.save(&self.path) {
            Ok(()) => self.notice.set_visible(false),
            Err(e) => self.say(&format!("Not saved: {e:#}")),
        }
    }

    fn say(&self, text: &str) {
        eprintln!("kmit: {text}");
        self.notice.set_label(text);
        self.notice.set_visible(true);
    }

    fn pick_image(&self, sender: &Sender) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Pictures"));
        filter.add_pixbuf_formats();
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Preview background")
            .filters(&filters)
            .build();
        let sender = sender.clone();
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |file| {
            // A cancelled dialog is an error and changes nothing.
            if let Some(path) = file.ok().and_then(|f| f.path()) {
                sender.input(Msg::Image(path));
            }
        });
    }
}

impl Appearance {
    fn sync(&mut self, config: &Config) {
        for slider in &self.sliders {
            let value = (slider.read)(config);
            let (min, max) = slider.range;
            slider.scale.set_range(min.min(value), max.max(value));
            slider.scale.set_value(value);
            slider
                .readout
                .set_label(&format!("{value:.0} {}", slider.unit));
        }
        self.layout[0].set_active(!config.is_bar());
        self.layout[1].set_active(config.is_bar());
        let style = &config.style;
        if !self.fonts.contains(&style.font) {
            self.fonts.push(style.font.clone());
            if let Some(list) = self.font.model().and_downcast::<gtk::StringList>() {
                list.append(&style.font);
            }
        }
        let current = self.fonts.iter().position(|f| *f == style.font);
        self.font.set_selected(current.unwrap_or(0) as u32);
        self.text.set(&style.text);
        self.background.set(&style.background);
    }
}

fn appearance(
    window: &gtk::Window,
    config: &Config,
    quiet: &Quiet,
    sender: &Sender,
) -> (gtk::Box, Appearance) {
    let cell = vbox("cell");
    cell.set_hexpand(true);
    cell.append(&label("Appearance", "heading"));
    let line = hbox(14, "field");
    line.append(&label("Layout", "fieldname"));
    let control = segmented("Layout");
    let layout = [(false, "Stacked"), (true, "Bar")].map(|(bar, name)| {
        let button = segment(&control, name, &format!("{name} layout"));
        let sender = sender.clone();
        button.connect_clicked(move |_| sender.input(Msg::Bar(bar)));
        button
    });
    line.append(&control);
    cell.append(&line);

    type Number = (
        &'static str,
        &'static str,
        (f64, f64),
        &'static str,
        fn(&Config) -> f64,
        fn(&mut Config, f64),
    );
    let numbers: [Number; 4] = [
        (
            "size",
            "Size",
            (10.0, 24.0),
            "px",
            |c| c.style.size.into(),
            |c, v| c.style.size = v as f32,
        ),
        (
            "opacity",
            "Opacity",
            (20.0, 100.0),
            "%",
            |c| (f64::from(c.style.opacity) * 100.0).round(),
            |c, v| c.style.opacity = v as f32 / 100.0,
        ),
        (
            "radius",
            "Corners",
            (0.0, 16.0),
            "px",
            |c| c.style.radius.into(),
            |c, v| c.style.radius = v as f32,
        ),
        (
            "margin",
            "Margin",
            (0.0, 48.0),
            "px",
            |c| c.placement.margin.into(),
            |c, v| c.placement.margin = v as i32,
        ),
    ];
    let sliders = numbers
        .into_iter()
        .map(|(key, name, range, unit, read, write)| {
            let line = hbox(14, "field");
            let title = label(name, "fieldname");
            line.append(&title);
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, range.0, range.1, 1.0);
            scale.set_hexpand(true);
            scale.set_round_digits(0);
            spoken(&scale, name);
            let_the_page_scroll(&scale);
            line.append(&scale);
            let readout = label("", "readout");
            readout.add_css_class("mono");
            readout.set_xalign(1.0);
            line.append(&readout);
            {
                let (sender, quiet, readout) = (sender.clone(), quiet.clone(), readout.clone());
                scale.connect_value_changed(move |s| {
                    if quiet.get() {
                        return;
                    }
                    let value = s.value().round();
                    readout.set_label(&format!("{value:.0} {unit}"));
                    sender.input(Msg::edit(key, move |c| write(c, value)));
                });
            }
            cell.append(&line);
            Slider {
                scale,
                readout,
                range,
                unit,
                read,
            }
        })
        .collect();

    let line = hbox(14, "field");
    line.append(&label("Font", "fieldname"));
    let mut fonts = font_families(window);
    if !fonts.contains(&config.style.font) {
        fonts.push(config.style.font.clone());
    }
    let names: Vec<&str> = fonts.iter().map(String::as_str).collect();
    let font = dropdown(&names, "Font");
    font.set_enable_search(true);
    font.set_expression(Some(gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        gtk::Expression::NONE,
        "string",
    )));
    font.add_css_class("mono");
    {
        let (sender, quiet) = (sender.clone(), quiet.clone());
        font.connect_selected_notify(move |d| {
            let Some(item) = d.selected_item().and_downcast::<gtk::StringObject>() else {
                return;
            };
            if !quiet.get() {
                let font = item.string().to_string();
                sender.input(Msg::edit("font", move |c| c.style.font.clone_from(&font)));
            }
        });
    }
    line.append(&font);
    line.append(&spacer());
    let text = Swatch::new(
        "text",
        "Text colour",
        |c, v| c.style.text = v,
        quiet,
        sender,
    );
    let background = Swatch::new(
        "background",
        "Background colour",
        |c, v| c.style.background = v,
        quiet,
        sender,
    );
    let colors = hbox(8, "");
    colors.append(&label("Text", ""));
    colors.append(&text.button);
    colors.append(&label("Background", ""));
    colors.append(&background.button);
    line.append(&colors);
    cell.append(&line);

    let appearance = Appearance {
        layout,
        sliders,
        fonts,
        font,
        text,
        background,
    };
    (cell, appearance)
}

/// A slider takes the mouse wheel by default, so scrolling the page across it
/// would change the setting.
fn let_the_page_scroll(scale: &gtk::Scale) {
    let controllers = scale.observe_controllers();
    let scrolls: Vec<gtk::EventController> = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .filter_map(|c| c.downcast::<gtk::EventControllerScroll>().ok())
        .map(|c| c.upcast())
        .collect();
    for controller in scrolls {
        scale.remove_controller(&controller);
    }
}

/// The bundled fonts first, then the installed families.
fn font_families(window: &gtk::Window) -> Vec<String> {
    let bundled = [DEFAULT_FONT, "Geist", "IBM Plex Sans Condensed", "Inter"];
    let mut installed: Vec<String> = window
        .pango_context()
        .list_families()
        .iter()
        .map(|f| f.name().to_string())
        .filter(|n| !bundled.contains(&n.as_str()))
        .collect();
    installed.sort_by_key(|n| n.to_lowercase());
    bundled
        .into_iter()
        .map(str::to_owned)
        .chain(installed)
        .collect()
}

fn shortcuts(window: &gtk::Window, sender: &Sender) {
    let keys = gtk::EventControllerKey::new();
    let sender = sender.clone();
    // After the focused control, so that a text field undoes its own typing.
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if modifiers.contains(gdk::ModifierType::CONTROL_MASK)
            && matches!(key, gdk::Key::z | gdk::Key::Z)
        {
            sender.input(Msg::Undo);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}

type Header = (
    gtk::WindowHandle,
    [(Preset, gtk::ToggleButton); 5],
    gtk::Button,
    gtk::Button,
);

fn header(sender: &Sender) -> Header {
    let bar = hbox(16, "header");
    bar.append(&label("Kmit", "app-name"));

    let control = segmented("Preset");
    let presets = Preset::ALL.map(|preset| {
        let name = match preset {
            Preset::Minimal => "Minimal",
            Preset::Compact => "Compact",
            Preset::Full => "Full",
            Preset::Bar => "Bar",
            Preset::Custom => "Custom",
        };
        let button = segment(&control, name, &format!("{name} preset"));
        let sender = sender.clone();
        button.connect_clicked(move |_| sender.input(Msg::Preset(preset)));
        (preset, button)
    });
    bar.append(&control);
    bar.append(&spacer());

    let button = |content: &str, name: &str, class: &str| {
        let button = gtk::Button::with_label(content);
        button.add_css_class(class);
        button.set_valign(gtk::Align::Center);
        spoken(&button, name);
        button
    };
    let undo = button("↶", "Undo", "icon");
    undo.set_tooltip_text(Some("Undo (Ctrl+Z)"));
    {
        let sender = sender.clone();
        undo.connect_clicked(move |_| sender.input(Msg::Undo));
    }
    bar.append(&undo);
    // Its name is its label, which changes.
    let pick = gtk::Button::with_label("Pick window");
    pick.add_css_class("primary");
    pick.set_valign(gtk::Align::Center);
    {
        let sender = sender.clone();
        pick.connect_clicked(move |_| sender.input(Msg::Pick));
    }
    bar.append(&pick);
    let close = button("✕", "Close", "icon");
    close.set_tooltip_text(Some("Close"));
    close.connect_clicked(|b| {
        if let Some(window) = b.root().and_downcast::<gtk::Window>() {
            window.close();
        }
    });
    bar.append(&close);

    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&bar));
    (handle, presets, undo, pick)
}

/// So that the shortcut does not measure this window.
fn say_when_focused(window: &gtk::Window) {
    let held = std::cell::RefCell::new(None);
    window.connect_is_active_notify(move |window| {
        let lock = window.is_active().then(ipc::hold_settings_focus).flatten();
        *held.borrow_mut() = lock;
    });
}

fn watch_width(window: &gtk::Window, sender: &Sender) {
    let narrow = std::cell::Cell::new(None);
    let sender = sender.clone();
    window.add_tick_callback(move |window, _| {
        let width = window.width();
        if width > 0 && narrow.replace(Some(width < NARROW)) != Some(width < NARROW) {
            sender.input(Msg::Narrow(width < NARROW));
        }
        glib::ControlFlow::Continue
    });
}

fn load_look(window: &gtk::Window) {
    window.add_css_class("kmit");
    // Pango can only load a font from a file.
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    for (name, bytes) in FONTS {
        let file = dir.join(format!("kmit-{name}.ttf"));
        if std::fs::write(&file, bytes).is_ok()
            && let Some(map) = window.pango_context().font_map()
        {
            use pango::prelude::FontMapExt as _;
            if let Err(e) = map.add_font_file(&file) {
                eprintln!("kmit: cannot load {name}: {e}");
            }
        }
    }
    if let Some(settings) = gtk::Settings::default() {
        // Start from GTK's own theme, not the desktop's.
        settings.set_gtk_theme_name(Some("Default"));
        settings.set_gtk_application_prefer_dark_theme(true);
    }
    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            // Above ~/.config/gtk-4.0/gtk.css, so the window looks the same
            // on every desktop and with every theme.
            gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
    }
}

/// Render the window's own widgets to a PNG.
fn screenshot(window: &gtk::Window, path: &std::path::Path) -> Result<()> {
    use anyhow::Context as _;
    let (width, height) = (window.width(), window.height());
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, width.into(), height.into());
    let node = snapshot.to_node().with_context(|| {
        format!(
            "nothing to draw at {width}x{height}, mapped {}",
            window.is_mapped()
        )
    })?;
    let renderer = window.renderer().context("window has no renderer")?;
    renderer.render_texture(&node, None).save_to_png(path)?;
    Ok(())
}
