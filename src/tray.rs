//! A tray icon with Settings and Stop, on desktops that have a tray. GNOME has
//! none without an extension; there kmit says nothing about it.

use std::path::PathBuf;
use std::sync::Arc;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub struct Tray {
    stop: Arc<dyn Fn() + Send + Sync>,
    config: Option<PathBuf>,
}

pub fn show(stop: Arc<dyn Fn() + Send + Sync>, config: Option<PathBuf>) -> Option<Handle<Tray>> {
    Tray { stop, config }.spawn().ok()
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
        vec![
            StandardItem {
                label: "Settings".into(),
                activate: Box::new(|tray: &mut Self, _| tray.open_settings()),
                ..StandardItem::default()
            }
            .into(),
            StandardItem {
                label: "Stop".into(),
                activate: Box::new(|tray: &mut Self, _| (tray.stop)()),
                ..StandardItem::default()
            }
            .into(),
        ]
    }
}

/// The application icon (see `data/dev.kmit.svg`), in the tray's ARGB order.
fn icon(size: u32) -> Option<ksni::Icon> {
    let mut pixmap = Pixmap::new(size, size)?;
    let mut path = PathBuilder::new();
    let points = [
        (3.0, 18.0),
        (9.0, 18.0),
        (13.0, 7.0),
        (19.0, 25.0),
        (23.0, 18.0),
        (29.0, 18.0),
    ];
    path.move_to(points[0].0, points[0].1);
    for (x, y) in &points[1..] {
        path.line_to(*x, *y);
    }
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(0x8F, 0xB4, 0xD9, 0xFF));
    paint.anti_alias = true;
    let stroke = Stroke {
        width: 3.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let scale = size as f32 / 32.0;
    pixmap.stroke_path(
        &path.finish()?,
        &paint,
        &stroke,
        Transform::from_scale(scale, scale),
        None,
    );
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
