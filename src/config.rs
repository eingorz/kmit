//! `~/.config/kmit/config.toml`: presets, placement and look.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Bundled with kmit.
pub const DEFAULT_FONT: &str = "IBM Plex Sans Condensed";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    Minimal,
    #[default]
    Compact,
    Full,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Self::Minimal, Self::Compact, Self::Full, Self::Custom];

    /// Built-in rows; `None` for `Custom`, whose rows come from the file.
    pub fn rows(self) -> Option<Vec<Vec<Metric>>> {
        use Metric::*;
        match self {
            Self::Minimal => Some(vec![vec![Fps]]),
            Self::Compact => Some(vec![vec![Fps, Frametime], vec![GpuUsage, CpuUsage]]),
            Self::Full => Some(vec![
                vec![Fps, Frametime],
                vec![Graph],
                vec![GpuUsage, GpuTemp, GpuPower],
                vec![CpuUsage, CpuTemp],
                vec![Vram, Ram],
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
            height: 2.0,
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
            size: 16.0,
            opacity: 0.8,
            radius: 4.0,
            background: "#0A0B0D".into(),
            text: "#E8E9EB".into(),
            warn_below: 60.0,
            warn_color: "#E0B465".into(),
            bad_below: 30.0,
            bad_color: "#E5736B".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub preset: Preset,
    /// Rows of the `custom` preset.
    pub rows: Vec<Vec<Metric>>,
    /// How often the numbers change.
    pub interval_ms: u64,
    /// Which GPU to report, in discovery order (discrete cards first).
    pub gpu: usize,
    pub placement: Placement,
    pub style: Style,
    pub graph: Graph,
    pub preview: Preview,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preset: Preset::default(),
            rows: Preset::Compact.rows().unwrap_or_default(),
            interval_ms: 250,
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
        // Write through a symlink instead of replacing it.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let dir = path.parent().context("the config path has no directory")?;
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let temporary = path.with_extension(format!("toml.{}", std::process::id()));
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
        assert_eq!(c.style.opacity, 0.8);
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
}
