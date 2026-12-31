//! `kmit settings`: one screen of tiles. Every change is written to the config
//! file at once, where a running overlay picks it up.

mod canvas;
mod edit;
mod inspector;
mod placement;
mod widgets;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use relm4::gtk::{self, gdk, gio, glib, pango, prelude::*};
use relm4::{ComponentParts, RelmApp, SimpleComponent};

use crate::config::{self, Anchor, Backdrop, Config, DEFAULT_FONT, Metric, Preset};
use widgets::{Sender, clear, color, label, named, row, slider, tile};

/// Below this window width the tiles stack in one column.
const NARROW: i32 = 860;
/// Roughly the width of the narrowest "Add" tile.
const CHIP_LINE: usize = 290;
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");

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

fn metric_name(metric: Metric) -> &'static str {
    match metric {
        Metric::Fps => "FPS",
        Metric::Frametime => "Frametime",
        Metric::Low1 => "1% low (approximate)",
        Metric::AvgFps => "Average FPS",
        Metric::Graph => "Graph",
        Metric::GpuUsage => "GPU load",
        Metric::GpuTemp => "GPU temperature",
        Metric::GpuPower => "GPU power",
        Metric::Vram => "VRAM",
        Metric::CpuUsage => "CPU load",
        Metric::CpuTemp => "CPU temperature",
        Metric::Ram => "RAM",
    }
}

type Change = Box<dyn Fn(&mut Config)>;

pub enum Msg {
    /// A change of one setting; the name groups undo steps.
    Edit(&'static str, Change),
    Preset(Preset),
    Select(Option<usize>),
    Move {
        from: usize,
        to: usize,
        drag: bool,
    },
    DragEnd,
    Add(Metric),
    /// Switch a metric of the selected row.
    Show(Metric, bool),
    RemoveRow,
    Place(Option<String>, Option<Anchor>),
    Backdrop(Backdrop),
    Image(PathBuf),
    Undo,
    Tick,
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

pub struct Settings {
    config: Config,
    path: PathBuf,
    /// The file could not be read; it is copied aside before the first write.
    broken: bool,
    history: edit::History,
    selected: Option<usize>,
    gpus: Vec<String>,
    fonts: Vec<String>,
    canvas: canvas::Canvas,
    window: gtk::Window,
    presets: [(Preset, gtk::ToggleButton); 4],
    undo: gtk::Button,
    notice: gtk::Label,
    inspector: gtk::Box,
    placement: gtk::Box,
    appearance: gtk::Box,
    add: gtk::Box,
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
        notice.set_max_width_chars(-1);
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
        window.set_default_size(options.width.unwrap_or(1040), options.height.unwrap_or(880));
        let (bar, presets, undo) = header(&sender);
        window.set_titlebar(Some(&bar));

        let canvas = canvas::Canvas::new(&sender);
        canvas.tile.set_hexpand(true);
        let gpus = canvas.sensors.gpu_names();
        let inspector = tile();
        let placement = tile();
        let appearance = tile();
        let add = tile();

        let grid = gtk::Grid::builder()
            .row_spacing(12)
            .column_spacing(12)
            .build();
        let tiles = [
            canvas.tile.clone(),
            inspector.clone(),
            placement.clone(),
            appearance.clone(),
            add.clone(),
        ];
        responsive(&window, &grid, tiles);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("page");
        page.append(&notice);
        page.append(&grid);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .child(&page)
            .build();
        window.set_child(Some(&scroll));
        shortcuts(&window, &sender);

        let fonts = font_families(&window);
        let mut model = Settings {
            config,
            path,
            broken,
            history: edit::History::default(),
            selected: None,
            gpus,
            fonts,
            canvas,
            window: window.clone(),
            presets,
            undo,
            notice,
            inspector,
            placement,
            appearance,
            add,
        };
        model.rebuild(&sender);
        model.canvas.tick(&model.config, model.selected);
        model.canvas.grab_focus();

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
        let selected = self.selected;
        // Whether the controls must be remade to show the new state.
        let mut rebuild = false;
        let mut key = "";
        match msg {
            Msg::Tick => {
                self.canvas.tick(&self.config, self.selected);
                return;
            }
            Msg::Edit(name, change) => {
                key = name;
                change(&mut self.config);
            }
            Msg::Preset(preset) => {
                self.config.preset = preset;
                self.selected = None;
                rebuild = true;
            }
            Msg::Select(row) => self.selected = row,
            Msg::Move { from, to, drag } => {
                key = if drag { "drag" } else { "" };
                self.selected = Some(edit::rows(&mut self.config, |r| {
                    edit::move_row(r, from, to)
                }));
                rebuild = true;
            }
            Msg::DragEnd => self.history.seal(),
            Msg::Add(metric) => {
                self.selected = Some(edit::rows(&mut self.config, |r| edit::add(r, metric)));
                rebuild = true;
            }
            Msg::Show(metric, on) => {
                if let Some(row) = self.selected {
                    self.selected = edit::rows(&mut self.config, |r| edit::set(r, row, metric, on));
                    rebuild = true;
                }
            }
            Msg::RemoveRow => {
                if let Some(row) = self.selected.take() {
                    edit::rows(&mut self.config, |r| {
                        if row < r.len() {
                            r.remove(row);
                        }
                    });
                    rebuild = true;
                }
            }
            Msg::Place(monitor, anchor) => {
                self.config.placement.monitor = monitor;
                if let Some(anchor) = anchor {
                    self.config.placement.anchor = anchor;
                }
                rebuild = true;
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
            Msg::Undo => {
                if let Some(previous) = self.history.undo() {
                    self.config = previous;
                    let rows = self.config.active_rows().len();
                    self.selected = self.selected.filter(|&i| i < rows);
                    self.save();
                    rebuild = true;
                }
                self.undo.set_sensitive(!self.history.is_empty());
                self.after(rebuild, &sender);
                return;
            }
        }
        if self.config != before {
            self.history.record(before, key, Instant::now());
            self.save();
        }
        rebuild |= selected != self.selected;
        self.after(rebuild, &sender);
    }
}

impl Settings {
    fn after(&mut self, rebuild: bool, sender: &Sender) {
        self.undo.set_sensitive(!self.history.is_empty());
        if rebuild {
            self.rebuild(sender);
        } else {
            self.sync_presets();
        }
        self.canvas.draw(&self.config, self.selected);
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

    fn sync_presets(&self) {
        for (preset, button) in &self.presets {
            button.set_active(*preset == self.config.preset);
        }
    }

    /// Remake the controls and give the keyboard back to the same one.
    fn rebuild(&mut self, sender: &Sender) {
        let mut focus = gtk::prelude::RootExt::focus(&self.window);
        while let Some(widget) = focus.clone() {
            if widget.widget_name().starts_with("k-") {
                break;
            }
            focus = widget.parent();
        }
        let focused = focus.map(|w| w.widget_name());
        self.sync_presets();
        inspector::fill(
            &self.inspector,
            &self.config,
            self.selected,
            &self.gpus,
            sender,
        );
        placement::fill(&self.placement, &self.config, sender);
        self.fill_appearance(sender);
        self.fill_add(sender);
        if let Some(name) = focused {
            match find(self.window.upcast_ref(), &name) {
                Some(widget) => {
                    widget.grab_focus();
                }
                None => self.canvas.grab_focus(),
            }
        }
    }

    fn fill_appearance(&self, sender: &Sender) {
        let tile = &self.appearance;
        clear(tile, "Appearance");
        let style = &self.config.style;

        let mut fonts: Vec<&str> = self.fonts.iter().map(String::as_str).collect();
        if !fonts.contains(&style.font.as_str()) {
            fonts.push(&style.font);
        }
        let list = gtk::DropDown::from_strings(&fonts);
        list.set_enable_search(true);
        list.set_expression(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            gtk::Expression::NONE,
            "string",
        )));
        let current = fonts.iter().position(|f| *f == style.font).unwrap_or(0);
        list.set_selected(current as u32);
        named(&list, "font", "Font");
        {
            let sender = sender.clone();
            list.connect_selected_notify(move |d| {
                let Some(item) = d.selected_item().and_downcast::<gtk::StringObject>() else {
                    return;
                };
                let font = item.string().to_string();
                sender.input(Msg::edit("font", move |c| c.style.font.clone_from(&font)));
            });
        }
        tile.append(&row("Font", &list));
        slider(
            tile,
            "size",
            "Size",
            (10.0, 32.0, 1.0),
            style.size.into(),
            |v| format!("{v:.0}"),
            |c, v| c.style.size = v as f32,
            sender,
        );
        slider(
            tile,
            "opacity",
            "Opacity",
            (20.0, 100.0, 1.0),
            (style.opacity * 100.0).into(),
            |v| format!("{v:.0} %"),
            |c, v| c.style.opacity = v as f32 / 100.0,
            sender,
        );
        slider(
            tile,
            "radius",
            "Corners",
            (0.0, 16.0, 1.0),
            style.radius.into(),
            |v| format!("{v:.0} px"),
            |c, v| c.style.radius = v as f32,
            sender,
        );
        let colors = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        colors.append(&color(
            "text",
            "Text colour",
            &style.text,
            |c, v| c.style.text = v,
            sender,
        ));
        colors.append(&color(
            "background",
            "Background colour",
            &style.background,
            |c, v| c.style.background = v,
            sender,
        ));
        tile.append(&row("Text and background", &colors));
    }

    /// Metrics that are not shown, and the refresh interval.
    fn fill_add(&self, sender: &Sender) {
        let tile = &self.add;
        clear(tile, "Add");
        let used = self.config.active_rows().concat();
        use Metric::*;
        // Left-aligned lines under the heading, broken by the width of the
        // labels so that the narrowest tile holds them.
        let chips = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let mut line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut width = 0;
        for (metric, short) in [
            (Fps, "FPS"),
            (Frametime, "Frametime"),
            (Graph, "Graph"),
            (AvgFps, "Average"),
            (Low1, "1% low ≈"),
            (GpuUsage, "GPU load"),
            (GpuTemp, "GPU temp"),
            (GpuPower, "GPU power"),
            (Vram, "VRAM"),
            (CpuUsage, "CPU load"),
            (CpuTemp, "CPU temp"),
            (Ram, "RAM"),
        ] {
            if used.contains(&metric) {
                continue;
            }
            let button = gtk::Button::with_label(short);
            button.add_css_class("chip");
            button.set_tooltip_text(Some(metric_name(metric)));
            named(
                &button,
                &format!("add-{metric:?}"),
                &format!("Add {}", metric_name(metric)),
            );
            let sender = sender.clone();
            button.connect_clicked(move |_| sender.input(Msg::Add(metric)));
            let estimate = 24 + 7 * short.chars().count();
            if width + estimate > CHIP_LINE && width > 0 {
                chips.append(&line);
                line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                width = 0;
            }
            width += estimate + 4;
            line.append(&button);
        }
        if width > 0 {
            chips.append(&line);
            tile.append(&chips);
        } else {
            tile.append(&label("Everything is shown.", "secondary"));
        }
        if !used.contains(&Low1) {
            tile.append(&label("1% low includes compositor jitter.", "secondary"));
        }
        slider(
            tile,
            "interval",
            "Interval",
            (100.0, 2000.0, 50.0),
            self.config.interval_ms as f64,
            |v| format!("{v:.0} ms"),
            |c, v| c.interval_ms = v as u64,
            sender,
        );
    }
}

fn find(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if widget.widget_name() == name {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        if let Some(found) = find(&c, name) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

/// The bundled fonts first, then the installed families.
fn font_families(window: &gtk::Window) -> Vec<String> {
    let bundled = [DEFAULT_FONT, "Inter"];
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
    gtk::HeaderBar,
    [(Preset, gtk::ToggleButton); 4],
    gtk::Button,
);

fn header(sender: &Sender) -> Header {
    let bar = gtk::HeaderBar::new();
    bar.set_show_title_buttons(false);
    bar.pack_start(&label("Kmit", "app-name"));

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let presets = Preset::ALL.map(|preset| {
        let name = match preset {
            Preset::Minimal => "Minimal",
            Preset::Compact => "Compact",
            Preset::Full => "Full",
            Preset::Custom => "Custom",
        };
        let button = gtk::ToggleButton::with_label(name);
        named(&button, name, &format!("{name} preset"));
        let sender = sender.clone();
        button.connect_clicked(move |_| sender.input(Msg::Preset(preset)));
        row.append(&button);
        (preset, button)
    });
    bar.set_title_widget(Some(&row));

    let close = gtk::Button::with_label("✕");
    close.add_css_class("flat");
    close.set_tooltip_text(Some("Close"));
    named(&close, "close", "Close");
    close.connect_clicked(|b| {
        if let Some(window) = b.root().and_downcast::<gtk::Window>() {
            window.close();
        }
    });
    let undo = gtk::Button::with_label("↶");
    undo.add_css_class("flat");
    undo.set_tooltip_text(Some("Undo (Ctrl+Z)"));
    named(&undo, "undo", "Undo");
    undo.set_sensitive(false);
    {
        let sender = sender.clone();
        undo.connect_clicked(move |_| sender.input(Msg::Undo));
    }
    bar.pack_end(&close);
    bar.pack_end(&undo);
    (bar, presets, undo)
}

/// Two rows of tiles when there is room, one column when there is not.
fn responsive(window: &gtk::Window, grid: &gtk::Grid, tiles: [gtk::Box; 5]) {
    let narrow = std::cell::Cell::new(None);
    let grid = grid.clone();
    let arrange = move |width: i32| {
        if narrow.replace(Some(width < NARROW)) == Some(width < NARROW) {
            return;
        }
        for tile in &tiles {
            if tile.parent().is_some() {
                grid.remove(tile);
            }
        }
        if width < NARROW {
            grid.set_column_homogeneous(false);
            for (i, tile) in tiles.iter().enumerate() {
                tile.set_hexpand(true);
                grid.attach(tile, 0, i as i32, 1, 1);
            }
        } else {
            // Six columns: the preview takes four beside the selection and
            // the metrics to add; position and appearance share the bottom.
            grid.set_column_homogeneous(true);
            let cells = [
                (0, 0, 4, 2),
                (4, 0, 2, 1),
                (0, 2, 3, 1),
                (3, 2, 3, 1),
                (4, 1, 2, 1),
            ];
            for (tile, (column, row, width, height)) in tiles.iter().zip(cells) {
                grid.attach(tile, column, row, width, height);
            }
        }
    };
    arrange(window.default_width());
    window.add_tick_callback(move |window, _| {
        if window.width() > 0 {
            arrange(window.width());
        }
        glib::ControlFlow::Continue
    });
}

fn load_look(window: &gtk::Window) {
    window.add_css_class("kmit");
    // Pango can only load a font from a file.
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let font = dir.join("kmit-Inter.ttf");
    if std::fs::write(&font, INTER).is_ok()
        && let Some(map) = window.pango_context().font_map()
    {
        use pango::prelude::FontMapExt as _;
        if let Err(e) = map.add_font_file(&font) {
            eprintln!("kmit: cannot load Inter: {e}");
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
