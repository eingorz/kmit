//! `kmit settings`, milestone 3a: the layout of the one-screen settings window.
//! Preset, size, opacity, corners and backdrop change the preview; nothing is
//! saved and the other controls do nothing yet.

mod canvas;
mod inspector;
mod placement;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use relm4::gtk::{self, gdk, glib, pango, prelude::*};
use relm4::{ComponentParts, ComponentSender, RelmApp, SimpleComponent};

use crate::config::{self, Config, Metric, Preset};

/// Below this window width the tiles stack in one column.
const NARROW: i32 = 860;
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

fn label(text: &str, class: &str) -> gtk::Label {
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

fn tile(title: &str) -> gtk::Box {
    let tile = gtk::Box::new(gtk::Orientation::Vertical, 8);
    tile.add_css_class("tile");
    if !title.is_empty() {
        tile.append(&label(title, "tile-title"));
    }
    tile
}

/// A name on the left, a widget on the right.
fn row(name: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let name = label(name, "");
    name.set_hexpand(true);
    row.append(&name);
    row.append(widget);
    row
}

#[derive(Debug)]
pub enum Msg {
    Preset(Preset),
    Size(f64),
    Opacity(f64),
    Radius(f64),
    Light(bool),
    Tick,
}

pub struct Settings {
    config: Config,
    canvas: canvas::Canvas,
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

    fn init(
        options: Options,
        window: gtk::Window,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        load_look(&window);
        let path = options.config.clone().unwrap_or_else(config::default_path);
        let config = Config::load(&path).unwrap_or_else(|e| {
            eprintln!("kmit: {e:#}");
            Config::default()
        });
        window.set_default_size(options.width.unwrap_or(1040), options.height.unwrap_or(720));
        window.set_titlebar(Some(&header(config.preset, &sender)));

        let canvas = canvas::Canvas::new(&sender);
        canvas.tile.set_hexpand(true);
        let inspector = inspector::build(&config);
        let placement = placement::build(&config);
        let appearance = appearance(&config, &sender);
        let add = tile("Add");

        let grid = gtk::Grid::builder()
            .row_spacing(12)
            .column_spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let tiles = [
            canvas.tile.clone(),
            inspector,
            placement,
            appearance,
            add.clone(),
        ];
        responsive(&window, &grid, tiles);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .child(&grid)
            .build();
        window.set_child(Some(&scroll));

        let mut model = Settings {
            config,
            canvas,
            add,
        };
        model.canvas.tick(&model.config, window.scale_factor());
        model.fill_add();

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

    fn update(&mut self, msg: Msg, _sender: ComponentSender<Self>) {
        let style = &mut self.config.style;
        match msg {
            Msg::Preset(preset) => {
                self.config.preset = preset;
                self.fill_add();
            }
            Msg::Size(v) => style.size = v.round() as f32,
            Msg::Opacity(v) => style.opacity = v as f32 / 100.0,
            Msg::Radius(v) => style.radius = v.round() as f32,
            Msg::Light(light) => self.canvas.set_light(light),
            Msg::Tick => {}
        }
        let scale = self.canvas.tile.scale_factor();
        match msg {
            Msg::Tick => self.canvas.tick(&self.config, scale),
            _ => self.canvas.draw(&self.config, scale),
        }
    }
}

impl Settings {
    /// Metrics the current preset does not show, and the refresh interval.
    fn fill_add(&self) {
        while let Some(child) = self.add.first_child().and_then(|c| c.next_sibling()) {
            self.add.remove(&child);
        }
        let used = self.config.active_rows().concat();
        // Grouped, so the chips stay short and the tile keeps its height.
        use Metric::*;
        let groups: [(&str, &[(Metric, &str)]); 4] = [
            ("FPS", &[(Frametime, "Frametime"), (Graph, "Graph")]),
            ("", &[(AvgFps, "Average"), (Low1, "1% low ≈")]),
            (
                "GPU",
                &[
                    (GpuUsage, "Load"),
                    (GpuTemp, "Temp"),
                    (GpuPower, "Power"),
                    (Vram, "VRAM"),
                ],
            ),
            (
                "CPU",
                &[(CpuUsage, "Load"), (CpuTemp, "Temp"), (Ram, "RAM")],
            ),
        ];
        // The group names share a column, so the chips line up.
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for (title, metrics) in groups {
            let mut unused = metrics.iter().filter(|(m, _)| !used.contains(m)).peekable();
            if unused.peek().is_none() {
                continue;
            }
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let name = label(title, "secondary");
            names.add_widget(&name);
            line.append(&name);
            for &(metric, short) in unused {
                let button = gtk::Button::with_label(short);
                button.add_css_class("chip");
                button.set_tooltip_text(Some(metric_name(metric)));
                button.update_property(&[gtk::accessible::Property::Label(metric_name(metric))]);
                line.append(&button);
            }
            lines.append(&line);
        }
        self.add.append(&lines);
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_vexpand(true);
        self.add.append(&spacer);
        if !used.contains(&Metric::Low1) {
            self.add
                .append(&label("1% low includes compositor jitter.", "secondary"));
        }
        let interval = label(&format!("{} ms", self.config.interval_ms), "secondary");
        interval.add_css_class("value");
        self.add.append(&row("Interval", &interval));
    }
}

fn header(active: Preset, sender: &ComponentSender<Settings>) -> gtk::HeaderBar {
    let bar = gtk::HeaderBar::new();
    bar.set_show_title_buttons(false);
    bar.pack_start(&label("Kmit", "app-name"));

    let presets = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut group: Option<gtk::ToggleButton> = None;
    for preset in Preset::ALL {
        let name = match preset {
            Preset::Minimal => "Minimal",
            Preset::Compact => "Compact",
            Preset::Full => "Full",
            Preset::Custom => "Custom",
        };
        let button = gtk::ToggleButton::with_label(name);
        button.set_group(group.as_ref());
        button.set_active(preset == active);
        let sender = sender.clone();
        button.connect_toggled(move |b| {
            if b.is_active() {
                sender.input(Msg::Preset(preset));
            }
        });
        group.get_or_insert_with(|| button.clone());
        presets.append(&button);
    }
    bar.set_title_widget(Some(&presets));

    let close = gtk::Button::with_label("✕");
    close.add_css_class("flat");
    close.set_tooltip_text(Some("Close"));
    close.connect_clicked(|b| {
        if let Some(window) = b.root().and_downcast::<gtk::Window>() {
            window.close();
        }
    });
    let undo = gtk::Button::with_label("↶");
    undo.add_css_class("flat");
    undo.set_tooltip_text(Some("Undo (Ctrl+Z)"));
    undo.set_sensitive(false);
    bar.pack_end(&close);
    bar.pack_end(&undo);
    bar
}

fn appearance(config: &Config, sender: &ComponentSender<Settings>) -> gtk::Box {
    let tile = tile("Appearance");
    let style = &config.style;
    /// Name, unit, minimum, maximum, value, message.
    type Slider = (&'static str, &'static str, f64, f64, f64, fn(f64) -> Msg);
    let sliders: [Slider; 3] = [
        ("Size", "", 10.0, 32.0, style.size.into(), Msg::Size),
        (
            "Opacity",
            " %",
            20.0,
            100.0,
            f64::from(style.opacity * 100.0),
            Msg::Opacity,
        ),
        (
            "Corners",
            " px",
            0.0,
            16.0,
            style.radius.into(),
            Msg::Radius,
        ),
    ];
    for (name, unit, min, max, value, msg) in sliders {
        let readout = label(&format!("{value:.0}{unit}"), "secondary");
        readout.add_css_class("value");
        tile.append(&row(name, &readout));
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, 1.0);
        scale.set_value(value);
        scale.update_property(&[gtk::accessible::Property::Label(name)]);
        let sender = sender.clone();
        scale.connect_value_changed(move |s| {
            readout.set_label(&format!("{:.0}{unit}", s.value()));
            sender.input(msg(s.value()));
        });
        tile.append(&scale);
    }
    let colors = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for color in [&style.text, &style.warn_color, &style.bad_color] {
        colors.append(&inspector::swatch(color));
    }
    tile.append(&row("Colours", &colors));
    tile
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
            for (i, tile) in tiles.iter().enumerate() {
                tile.set_hexpand(true);
                grid.attach(tile, 0, i as i32, 1, 1);
            }
        } else {
            // Six columns: the preview takes four, the lower tiles two each.
            grid.set_column_homogeneous(true);
            let cells = [(0, 0, 4), (4, 0, 2), (0, 1, 2), (2, 1, 2), (4, 1, 2)];
            for (tile, (column, row, span)) in tiles.iter().zip(cells) {
                grid.attach(tile, column, row, span, 1);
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
