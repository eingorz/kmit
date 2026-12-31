//! `~/.config/kmit/config.toml`: presets, placement and look.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Bundled with kmit.
pub const DEFAULT_FONT: &str = "Geist Mono";

/// Anything the overlay can show.
/// The declaration order is the order within a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Metric {
    Fps,
    Frametime,
    /// Approximate: includes compositor jitter, so it is in no preset.
    #[serde(rename = "low-1pct")]
    Low1,
    AvgFps,
    Graph,
    GpuUsage,
    GpuTemp,
    GpuPower,
    Vram,
    CpuUsage,
    CpuTemp,
    Ram,
}

impl Metric {
    /// Metrics of one group that follow each other share an overlay line.
    fn group(self) -> u8 {
        use Metric::*;
        match self {
            Fps | Frametime => 0,
            Graph => 1,
            GpuUsage | GpuTemp | GpuPower => 2,
            CpuUsage | CpuTemp => 3,
            Vram => 4,
            Ram => 5,
            AvgFps => 6,
            Low1 => 7,
        }
    }
}

/// An entry of the metric list in the settings. Memory is VRAM and RAM.
/// The declaration order is the list's initial order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Item {
    Fps,
    Frametime,
    Graph,
    GpuUsage,
    GpuTemp,
    GpuPower,
    CpuUsage,
    CpuTemp,
    Memory,
    AvgFps,
    #[serde(rename = "low-1pct")]
    Low1,
}

impl Item {
    pub const ALL: [Item; 11] = [
        Self::Fps,
        Self::Frametime,
        Self::Graph,
        Self::GpuUsage,
        Self::GpuTemp,
        Self::GpuPower,
        Self::CpuUsage,
        Self::CpuTemp,
        Self::Memory,
        Self::AvgFps,
        Self::Low1,
    ];

    pub fn of(metric: Metric) -> Self {
        match metric {
            Metric::Fps => Self::Fps,
            Metric::Frametime => Self::Frametime,
            Metric::Graph => Self::Graph,
            Metric::GpuUsage => Self::GpuUsage,
            Metric::GpuTemp => Self::GpuTemp,
            Metric::GpuPower => Self::GpuPower,
            Metric::CpuUsage => Self::CpuUsage,
            Metric::CpuTemp => Self::CpuTemp,
            Metric::Vram | Metric::Ram => Self::Memory,
            Metric::AvgFps => Self::AvgFps,
            Metric::Low1 => Self::Low1,
        }
    }

    /// What switching the entry on shows.
    pub fn metrics(self) -> &'static [Metric] {
        match self {
            Self::Fps => &[Metric::Fps],
            Self::Frametime => &[Metric::Frametime],
            Self::Graph => &[Metric::Graph],
            Self::GpuUsage => &[Metric::GpuUsage],
            Self::GpuTemp => &[Metric::GpuTemp],
            Self::GpuPower => &[Metric::GpuPower],
            Self::CpuUsage => &[Metric::CpuUsage],
            Self::CpuTemp => &[Metric::CpuTemp],
            Self::Memory => &[Metric::Vram, Metric::Ram],
            Self::AvgFps => &[Metric::AvgFps],
            Self::Low1 => &[Metric::Low1],
        }
    }
}

/// The overlay's lines for metrics in reading order.
pub fn lines(metrics: &[Metric]) -> Vec<Vec<Metric>> {
    metrics
        .chunk_by(|a, b| a.group() == b.group())
        .map(<[Metric]>::to_vec)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    Minimal,
    #[default]
    Compact,
    Full,
    Bar,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 5] = [
        Self::Minimal,
        Self::Compact,
        Self::Full,
        Self::Bar,
        Self::Custom,
    ];

    /// Built-in rows; `None` for `Custom`, whose rows come from the file.
    pub fn rows(self) -> Option<Vec<Vec<Metric>>> {
        use Metric::*;
        match self {
            Self::Minimal => Some(vec![vec![Fps]]),
            Self::Compact => Some(vec![vec![Fps, Frametime], vec![GpuUsage], vec![CpuUsage]]),
            // The bar shows what Full does, on one line.
            Self::Full | Self::Bar => Some(vec![
                vec![Fps, Frametime],
                vec![Graph],
                vec![GpuUsage, GpuTemp, GpuPower],
                vec![CpuUsage, CpuTemp],
                vec![Vram],
                vec![Ram],
            ]),
            Self::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Placement {
    /// Output name such as `DP-1`; the primary monitor when unset.
    pub monitor: Option<String>,
    pub anchor: Anchor,
    pub margin: i32,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            monitor: None,
            anchor: Anchor::TopLeft,
            margin: 16,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Graph {
    /// Seconds of frame history, 1 to 10.
    pub seconds: f32,
    /// Height in multiples of the text size.
    pub height: f32,
    /// Frame time at the top edge in ms; 0 is three times the median.
    pub max_ms: f32,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            seconds: 3.0,
            height: 2.1,
            max_ms: 0.0,
        }
    }
}

impl Graph {
    pub fn span_ns(&self) -> u64 {
        (f64::from(self.seconds.clamp(1.0, 10.0)) * 1e9) as u64
    }
}

/// What the settings preview is shown against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backdrop {
    #[default]
    Dark,
    Light,
    Image,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preview {
    pub backdrop: Backdrop,
    pub image: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// Font family of the overlay.
    pub font: String,
    /// Base text size in pixels.
    pub size: f32,
    /// Background opacity, 0 to 1.
    pub opacity: f32,
    pub radius: f32,
    pub background: String,
    pub text: String,
    pub warn_below: f64,
    pub warn_color: String,
    pub bad_below: f64,
    pub bad_color: String,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font: DEFAULT_FONT.into(),
            size: 15.0,
            opacity: 0.88,
            radius: 6.0,
            background: "#080808".into(),
            text: "#F2F2F2".into(),
            warn_below: 60.0,
            warn_color: "#F5B544".into(),
            bad_below: 30.0,
            bad_color: "#FF6166".into(),
        }
    }
}

/// Which window `kmit toggle` measures when nothing is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToggleWindow {
    /// Without asking; GNOME only.
    #[default]
    Focused,
    Ask,
}

/// A value this version does not know is the default, not a broken file.
impl<'de> Deserialize<'de> for ToggleWindow {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = toml::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("ask") => Self::Ask,
            _ => Self::Focused,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub preset: Preset,
    /// Rows of the `custom` preset.
    pub rows: Vec<Vec<Metric>>,
    /// Order of the metric list in the settings, including what is switched
    /// off; empty until the list is changed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<Item>,
    /// How often the numbers change.
    pub interval_ms: u64,
    /// The `custom` preset is laid out as a bar.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bar: bool,
    /// Send a notification when a measurement ends.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub notify: bool,
    /// Left out of the file while it is the default, which 0.3.0 can read.
    #[serde(skip_serializing_if = "is_default")]
    pub toggle_window: ToggleWindow,
    /// Which GPU to report, in discovery order (discrete cards first).
    pub gpu: usize,
    pub placement: Placement,
    pub style: Style,
    pub graph: Graph,
    pub preview: Preview,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preset: Preset::default(),
            rows: Preset::Compact.rows().unwrap_or_default(),
            order: Vec::new(),
            interval_ms: 250,
            bar: false,
            notify: true,
            toggle_window: ToggleWindow::default(),
            gpu: 0,
            placement: Placement::default(),
            style: Style::default(),
            graph: Graph::default(),
            preview: Preview::default(),
        }
    }
}

impl Config {
    pub fn active_rows(&self) -> Vec<Vec<Metric>> {
        self.preset.rows().unwrap_or_else(|| self.rows.clone())
    }

    /// Whether the overlay is one line.
    pub fn is_bar(&self) -> bool {
        self.preset == Preset::Bar || (self.preset == Preset::Custom && self.bar)
    }

    /// Shown metrics in reading order, each once.
    pub fn shown(&self) -> Vec<Metric> {
        let mut shown = Vec::new();
        for metric in self.active_rows().into_iter().flatten() {
            if !shown.contains(&metric) {
                shown.push(metric);
            }
        }
        shown
    }

    /// The overlay's lines, see [`lines`].
    pub fn lines(&self) -> Vec<Vec<Metric>> {
        lines(&self.shown())
    }

    /// Every entry with what it shows, in list order. Entries that are off
    /// keep their place; the others follow the order of the overlay.
    pub fn list(&self) -> Vec<(Item, Vec<Metric>)> {
        let mut shown: Vec<(Item, Vec<Metric>)> = Vec::new();
        for metric in self.shown() {
            let item = Item::of(metric);
            match shown.iter_mut().find(|(i, _)| *i == item) {
                Some((_, metrics)) => metrics.push(metric),
                None => shown.push((item, vec![metric])),
            }
        }
        let mut order = Vec::new();
        for &item in self.order.iter().chain(&Item::ALL) {
            if !order.contains(&item) {
                order.push(item);
            }
        }
        let is_shown: Vec<bool> = order
            .iter()
            .map(|i| shown.iter().any(|(s, _)| s == i))
            .collect();
        let mut shown = shown.into_iter();
        order
            .into_iter()
            .zip(is_shown)
            .filter_map(|(item, on)| {
                if on {
                    shown.next()
                } else {
                    Some((item, Vec::new()))
                }
            })
            .collect()
    }

    /// A missing file is the default configuration.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Replace the file in one step, so a reader never sees half of it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string(self).context("cannot serialise the settings")?;
        write(path, &text)
    }
}

/// Replace a file in one step.
pub fn write(path: &Path, text: &str) -> Result<()> {
    // Write through a symlink instead of replacing it.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let dir = path.parent().context("the config path has no directory")?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    let written = std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}

pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    base.join("kmit/config.toml")
}

/// Reloads the file when it changes. A broken edit keeps the last good value.
pub struct Watcher {
    path: PathBuf,
    /// The file as last read; `None` when it could not be read.
    text: Option<String>,
    pub config: Config,
}

impl Watcher {
    pub fn new(path: PathBuf) -> Self {
        let mut watcher = Self {
            text: None,
            config: Config::default(),
            path,
        };
        watcher.text = std::fs::read_to_string(&watcher.path).ok();
        watcher.reload();
        watcher
    }

    fn reload(&mut self) {
        match Config::load(&self.path) {
            Ok(config) => self.config = config,
            Err(e) => eprintln!("kmit: {e:#}"),
        }
    }

    /// Returns true when the configuration changed. The file is small enough
    /// to compare whole, which misses no write however quickly it follows.
    pub fn poll(&mut self) -> bool {
        let text = std::fs::read_to_string(&self.path).ok();
        if text == self.text {
            return false;
        }
        self.text = text;
        let old = self.config.clone();
        self.reload();
        old != self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_keeps_defaults() {
        let c: Config = toml::from_str("preset = \"full\"\n[style]\nsize = 20").unwrap();
        assert_eq!(c.preset, Preset::Full);
        assert_eq!(c.style.size, 20.0);
        assert_eq!(c.style.opacity, 0.88);
        assert_eq!(c.interval_ms, 250);
    }

    #[test]
    fn round_trip_and_custom_rows() {
        let c = Config {
            preset: Preset::Custom,
            rows: vec![vec![Metric::Low1]],
            ..Config::default()
        };
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("low-1pct"), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
        assert_eq!(c.active_rows(), vec![vec![Metric::Low1]]);
    }

    #[test]
    fn no_preset_contains_the_1pct_low() {
        for preset in Preset::ALL {
            assert!(
                !preset
                    .rows()
                    .unwrap_or_default()
                    .concat()
                    .contains(&Metric::Low1)
            );
        }
    }

    #[test]
    fn missing_file_is_default_and_typos_are_errors() {
        assert_eq!(
            Config::load(Path::new("/nonexistent/kmit.toml")).unwrap(),
            Config::default()
        );
        assert!(toml::from_str::<Config>("presett = \"full\"").is_err());
    }

    #[test]
    fn save_is_atomic_and_watched() {
        let dir = std::env::temp_dir().join(format!("kmit-test-save-{}", std::process::id()));
        let path = dir.join("kmit/config.toml");
        let mut watcher = Watcher::new(path.clone());
        assert!(!watcher.poll());

        let mut config = Config::default();
        config.style.size = 20.0;
        config.preview.image = Some("/some/picture.png".into());
        config.save(&path).unwrap();
        assert!(watcher.poll());
        assert_eq!(watcher.config, config);
        assert_eq!(std::fs::read_dir(dir.join("kmit")).unwrap().count(), 1);

        std::fs::write(&path, "size = [broken").unwrap();
        assert!(!watcher.poll(), "a broken file keeps the last good value");
        assert_eq!(watcher.config, config);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// As written by 0.1.0, which saved every field.
    const V0_1: &str = r##"
preset = "custom"
rows = [["graph"], ["fps"], ["gpu-usage", "vram", "cpu-usage"]]
interval_ms = 500
gpu = 1

[placement]
monitor = "DP-2"
anchor = "bottom-right"
margin = 80

[style]
font = "IBM Plex Sans Condensed"
size = 22.0
opacity = 0.5
radius = 4.0
background = "#0A0B0D"
text = "#E8E9EB"
warn_below = 90.0
warn_color = "#123456"
bad_below = 45.0
bad_color = "#654321"

[graph]
seconds = 5.0
height = 2.0
max_ms = 30.0

[preview]
backdrop = "light"
"##;

    #[test]
    fn a_0_1_0_file_keeps_its_settings() {
        use Metric::*;
        let c: Config = toml::from_str(V0_1).unwrap();
        assert_eq!((c.interval_ms, c.gpu), (500, 1));
        assert_eq!(c.placement.monitor.as_deref(), Some("DP-2"));
        assert_eq!(c.placement.margin, 80);
        assert_eq!(c.style.font, "IBM Plex Sans Condensed");
        assert_eq!(c.style.warn_color, "#123456");
        assert_eq!(c.graph.max_ms, 30.0);
        assert_eq!(c.shown(), [Graph, Fps, GpuUsage, Vram, CpuUsage]);
        assert_eq!(
            c.lines(),
            [
                vec![Graph],
                vec![Fps],
                vec![GpuUsage],
                vec![Vram],
                vec![CpuUsage]
            ]
        );
        // Saving it again loses nothing.
        let text = toml::to_string(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    #[test]
    fn neighbours_of_one_group_share_a_line() {
        use Metric::*;
        assert_eq!(
            lines(&[Fps, Frametime, GpuUsage, GpuPower, CpuUsage, GpuTemp]),
            [
                vec![Fps, Frametime],
                vec![GpuUsage, GpuPower],
                vec![CpuUsage],
                vec![GpuTemp]
            ]
        );
    }

    #[test]
    fn entries_that_are_off_keep_their_place() {
        let c = Config {
            preset: Preset::Custom,
            rows: vec![vec![Metric::CpuUsage], vec![Metric::Fps]],
            ..Config::default()
        };
        let list = c.list();
        assert_eq!(list.len(), Item::ALL.len());
        assert_eq!(list[0].0, Item::CpuUsage);
        assert_eq!(list[1], (Item::Frametime, vec![]));
        assert_eq!(list[6].0, Item::Fps);
    }

    #[test]
    fn the_toggle_window_never_breaks_loading() {
        let read = |text: &str| toml::from_str::<Config>(text).unwrap().toggle_window;
        assert_eq!(read("preset = \"full\""), ToggleWindow::Focused);
        assert_eq!(read("toggle_window = \"ask\""), ToggleWindow::Ask);
        assert_eq!(read("toggle_window = \"monitor\""), ToggleWindow::Focused);
        assert_eq!(read("toggle_window = 3"), ToggleWindow::Focused);

        let mut config = Config::default();
        assert!(!toml::to_string(&config).unwrap().contains("toggle_window"));
        config.toggle_window = ToggleWindow::Ask;
        let text = toml::to_string(&config).unwrap();
        assert_eq!(read(&text), ToggleWindow::Ask);
    }
}
