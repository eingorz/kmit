//! `~/.config/kmit/config.toml`: presets, placement and look.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Anything the overlay can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct Style {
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
    modified: Option<SystemTime>,
    pub config: Config,
}

impl Watcher {
    pub fn new(path: PathBuf) -> Self {
        let mut watcher = Self {
            modified: None,
            config: Config::default(),
            path,
        };
        watcher.modified = watcher.mtime();
        watcher.reload();
        watcher
    }

    fn mtime(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
    }

    fn reload(&mut self) {
        match Config::load(&self.path) {
            Ok(config) => self.config = config,
            Err(e) => eprintln!("kmit: {e:#}"),
        }
    }

    /// Returns true when the configuration changed.
    pub fn poll(&mut self) -> bool {
        let modified = self.mtime();
        if modified == self.modified {
            return false;
        }
        self.modified = modified;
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
}
