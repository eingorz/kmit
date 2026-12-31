//! A tray icon with the commands and the settings, on desktops that have a tray. GNOME has
//! none without an extension; there kmit says nothing about it.

use std::path::PathBuf;
use std::sync::Arc;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Transform};

/// The same commands as on the command line.
type Commands = Arc<dyn Fn(&str) -> String + Send + Sync>;

pub struct Tray {
    commands: Commands,
    config: Option<PathBuf>,
}

pub fn show(commands: Commands, config: Option<PathBuf>) -> Option<Handle<Tray>> {
    Tray { commands, config }.spawn().ok()
}

impl Tray {
    fn open_settings(&self) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mut command = std::process::Command::new(exe);
        command.arg("settings");
        if let Some(config) = &self.config {
            command.arg("--config").arg(config);
        }
        match command.spawn() {
            // Reaped in the background so that no zombie is left.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => eprintln!("kmit: cannot open the settings: {e}"),
        }
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "dev.kmit".into()
    }

    fn title(&self) -> String {
        "Kmit".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        icon(32).into_iter().collect()
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.open_settings();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let command = |label: &str, command: &'static str| {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |tray: &mut Self, _| {
                    (tray.commands)(command);
                }),
                ..StandardItem::default()
            }
            .into()
        };
        vec![
            command("Show or hide overlay", "toggle"),
            command("Set baseline", "compare"),
            command("Clear baseline", "compare clear"),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Settings".into(),
                activate: Box::new(|tray: &mut Self, _| tray.open_settings()),
                ..StandardItem::default()
            }
            .into(),
            command("Stop", "stop"),
        ]
    }
}

/// The bars of the K in `data/dev.kmit.svg`, fitted to a 32 px grid:
/// (x, y, height), each 3 px wide.
const BARS: [(u8, u8, u8); 7] = [
    (5, 5, 22),
    (10, 14, 4),
    (15, 11, 10),
    (20, 8, 5),
    (20, 19, 5),
    (25, 5, 5),
    (25, 22, 5),
];

/// A square with rounded corners, `inset` from the edges of the 32 px grid.
fn tile(inset: f32, radius: f32) -> Option<Path> {
    let (a, b) = (inset, 32.0 - inset);
    // Distance of a cubic control point that approximates a quarter circle.
    let k = radius * 0.447_715;
    let mut path = PathBuilder::new();
    path.move_to(a + radius, a);
    path.line_to(b - radius, a);
    path.cubic_to(b - k, a, b, a + k, b, a + radius);
    path.line_to(b, b - radius);
    path.cubic_to(b, b - k, b - k, b, b - radius, b);
    path.line_to(a + radius, b);
    path.cubic_to(a + k, b, a, b - k, a, b - radius);
    path.line_to(a, a + radius);
    path.cubic_to(a, a + k, a + k, a, a + radius, a);
    path.close();
    path.finish()
}

/// The application icon in the tray's ARGB order. Sharp at 32 px.
fn icon(size: u32) -> Option<ksni::Icon> {
    let mut pixmap = Pixmap::new(size, size)?;
    let scale = size as f32 / 32.0;
    let transform = Transform::from_scale(scale, scale);
    let mut paint = Paint::default();
    // The edge keeps the dark tile apart from a dark panel.
    for (inset, radius, shade) in [(0.0, 7.0, 0x3A), (1.0, 6.0, 0x0A)] {
        paint.set_color(Color::from_rgba8(shade, shade, shade, 0xFF));
        let path = tile(inset, radius)?;
        pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
    }
    paint.set_color(Color::from_rgba8(0xED, 0xED, 0xED, 0xFF));
    paint.anti_alias = false;
    for (x, y, height) in BARS {
        let bar = Rect::from_xywh(x.into(), y.into(), 3.0, height.into())?;
        pixmap.fill_rect(bar, &paint, transform, None);
    }
    let data = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let p = p.demultiply();
            [p.alpha(), p.red(), p.green(), p.blue()]
        })
        .collect();
    Some(ksni::Icon {
        width: size as i32,
        height: size as i32,
        data,
    })
}
