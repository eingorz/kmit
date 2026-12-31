//! The screen: the overlay at 1:1 on a stand-in for the monitor, drawn by the
//! same renderer as over the game, with eight markers that place it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk::{self, cairo, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Sender, hbox, label, rounded, segment, segmented, spacer, spoken, vbox};
use crate::config::{Anchor, Backdrop, Config};
use crate::overlay::{position, primary_monitor};
use crate::render::{Data, Renderer};
use crate::sensors::Sensors;
use crate::stats::{self, Reading};

/// Smallest height of the stage, wide and narrow.
const HEIGHT: (i32, i32) = (420, 340);

/// Anchors by their place in a 3×3 grid; the centre is not one.
const GRID: [[Option<Anchor>; 3]; 3] = [
    [
        Some(Anchor::TopLeft),
        Some(Anchor::Top),
        Some(Anchor::TopRight),
    ],
    [Some(Anchor::Left), None, Some(Anchor::Right)],
    [
        Some(Anchor::BottomLeft),
        Some(Anchor::Bottom),
        Some(Anchor::BottomRight),
    ],
];

fn anchor_name(anchor: Anchor) -> &'static str {
    match anchor {
        Anchor::TopLeft => "top left",
        Anchor::Top => "top middle",
        Anchor::TopRight => "top right",
        Anchor::Left => "middle left",
        Anchor::Right => "middle right",
        Anchor::BottomLeft => "bottom left",
        Anchor::Bottom => "bottom middle",
        Anchor::BottomRight => "bottom right",
    }
}

/// The anchor one arrow key away; the centre is stepped over.
fn step(anchor: Anchor, (dx, dy): (i32, i32)) -> Anchor {
    let (mut x, mut y) = (0, 0);
    for (row, line) in GRID.iter().enumerate() {
        if let Some(column) = line.iter().position(|&a| a == Some(anchor)) {
            (x, y) = (column, row);
        }
    }
    let move_by = |v: usize, d: i32| (v as i32 + d).clamp(0, 2) as usize;
    let (mut nx, mut ny) = (move_by(x, dx), move_by(y, dy));
    if GRID[ny][nx].is_none() {
        (nx, ny) = (move_by(nx, dx), move_by(ny, dy));
    }
    GRID[ny][nx].unwrap_or(anchor)
}

/// What the two drawing areas show.
#[derive(Default)]
struct View {
    overlay: Option<cairo::ImageSurface>,
    /// Overlay size in logical pixels.
    size: (f64, f64),
    anchor: Anchor,
    margin: i32,
    backdrop: Backdrop,
    image: Option<cairo::ImageSurface>,
}

pub struct Stage {
    pub cell: gtk::Box,
    stack: gtk::Overlay,
    background: gtk::DrawingArea,
    front: gtk::DrawingArea,
    view: Rc<RefCell<View>>,
    markers: Vec<(Anchor, gtk::ToggleButton)>,
    monitors: gtk::Box,
    /// Buttons of the monitor control with their connector names.
    screens: Vec<(Option<String>, gtk::ToggleButton)>,
    backdrops: [gtk::ToggleButton; 3],
    source: gtk::Label,
    renderer: Renderer,
    pub sensors: Sensors,
    /// What the preview shows: live readings, or sample frame data.
    pub data: Data,
    loaded_image: Option<PathBuf>,
    min_height: i32,
}

impl Stage {
    pub fn new(sender: &Sender) -> Self {
        let cell = vbox("stagecell");
        cell.set_hexpand(true);

        let bar = hbox(12, "bar");
        bar.append(&label("Screen", "heading"));
        let monitors = segmented("Monitor");
        bar.append(&monitors);
        bar.append(&spacer());
        let control = segmented("Preview background");
        let backdrops = [
            (Backdrop::Dark, "Dark"),
            (Backdrop::Light, "Light"),
            (Backdrop::Image, "Image"),
        ]
        .map(|(backdrop, name)| {
            let button = segment(&control, name, &format!("{name} background"));
            let sender = sender.clone();
            button.connect_clicked(move |_| sender.input(Msg::Backdrop(backdrop)));
            button
        });
        backdrops[2].set_tooltip_text(Some("Choose again to pick another picture"));
        bar.append(&control);
        cell.append(&bar);

        let view = Rc::new(RefCell::new(View::default()));
        let background = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .content_height(HEIGHT.0)
            .build();
        {
            let view = view.clone();
            background.set_draw_func(move |_, cr, width, height| {
                // A failed draw leaves the preview blank until the next one.
                let _ = draw_background(&view.borrow(), cr, width.into(), height.into());
            });
        }
        let stack = gtk::Overlay::new();
        stack.add_css_class("stage");
        stack.set_vexpand(true);
        stack.set_child(Some(&background));

        let mut markers = Vec::new();
        for (y, line) in GRID.iter().enumerate() {
            for (x, anchor) in line.iter().enumerate() {
                let Some(anchor) = *anchor else { continue };
                let marker = marker(anchor, sender);
                let align = [gtk::Align::Start, gtk::Align::Center, gtk::Align::End];
                marker.set_halign(align[x]);
                marker.set_valign(align[y]);
                stack.add_overlay(&marker);
                markers.push((anchor, marker));
            }
        }
        // Above the markers and transparent to the pointer.
        let front = gtk::DrawingArea::builder().can_target(false).build();
        {
            let view = view.clone();
            let markers = markers.clone();
            front.set_draw_func(move |front, cr, width, height| {
                let ring = front
                    .root()
                    .and_downcast::<gtk::Window>()
                    .is_some_and(|w| w.gets_focus_visible())
                    && markers.iter().any(|(_, m)| m.has_focus() && m.is_active());
                let _ = draw_overlay(&view.borrow(), ring, cr, width, height);
            });
        }
        stack.add_overlay(&front);
        for (_, marker) in &markers {
            let front = front.clone();
            marker.connect_has_focus_notify(move |_| front.queue_draw());
        }
        for (_, marker) in &markers {
            let front = front.clone();
            marker.connect_toggled(move |_| front.queue_draw());
        }
        cell.append(&stack);

        let foot = hbox(12, "foot");
        foot.append(&label("Click a marker to move the overlay", ""));
        foot.append(&spacer());
        let source = label("", "");
        foot.append(&source);
        cell.append(&foot);

        let data = sample();
        let mut stage = Self {
            cell,
            stack,
            background,
            front,
            view,
            markers,
            monitors,
            screens: Vec::new(),
            backdrops,
            source,
            renderer: Renderer::new(),
            sensors: Sensors::new(),
            data,
            loaded_image: None,
            min_height: HEIGHT.0,
        };
        stage.find_monitors(sender);
        stage
    }

    pub fn set_narrow(&mut self, narrow: bool) {
        self.min_height = if narrow { HEIGHT.1 } else { HEIGHT.0 };
    }

    /// Make the monitor control show the monitors there are.
    pub fn find_monitors(&mut self, sender: &Sender) {
        while let Some(child) = self.monitors.first_child() {
            self.monitors.remove(&child);
        }
        let monitors: Vec<gdk::Monitor> = gdk::Display::default()
            .map(|d| d.monitors().iter::<gdk::Monitor>().flatten().collect())
            .unwrap_or_default();
        self.screens = monitors
            .iter()
            .enumerate()
            .map(|(i, monitor)| {
                let connector: Option<String> = monitor.connector().map(Into::into);
                let shown = connector
                    .clone()
                    .unwrap_or_else(|| format!("Screen {}", i + 1));
                let lines = monitor.geometry().height() * monitor.scale_factor();
                let button = segment(
                    &self.monitors,
                    &format!("{shown} {lines}p"),
                    &format!("Monitor {shown}, {lines}p"),
                );
                let (sender, name) = (sender.clone(), connector.clone());
                button.connect_clicked(move |_| sender.input(Msg::Place(name.clone(), None)));
                (connector, button)
            })
            .collect();
    }

    /// Logical width of the monitor the overlay goes to.
    fn monitor_width(&self, config: &Config) -> Option<i32> {
        let wanted = config.placement.monitor.clone().or_else(primary_monitor);
        let monitors = gdk::Display::default()?.monitors();
        let all: Vec<gdk::Monitor> = monitors.iter::<gdk::Monitor>().flatten().collect();
        all.iter()
            .find(|m| m.connector().map(String::from) == wanted)
            .or_else(|| all.first())
            .map(|m| m.geometry().width())
    }

    pub fn draw(&mut self, config: &Config, live: bool) {
        let mut data = self.data.clone();
        data.intervals_ms = newest(&data.intervals_ms, config.graph.span_ns() as f32 / 1e6);

        let scale = self.front.scale_factor().max(1);
        // As wide as on the chosen monitor, so that a bar wraps as it will there.
        let room = self
            .monitor_width(config)
            .map(|width| ((width - 2 * config.placement.margin.max(0)) * scale) as f32);
        let rendered = self.renderer.render(config, &data, scale as f32, room);
        let k = f64::from(scale);
        let size = (
            f64::from(rendered.pixmap.width()) / k,
            f64::from(rendered.pixmap.height()) / k,
        );
        let surface = surface(
            rendered.pixmap.data(),
            rendered.pixmap.width() as i32,
            rendered.pixmap.height() as i32,
        );
        if let Some(surface) = &surface {
            surface.set_device_scale(k, k);
        }
        let margin = config.placement.margin.max(0);
        self.background
            .set_content_height((size.1 as i32 + 2 * margin.min(48)).max(self.min_height));

        if config.preview.image != self.loaded_image {
            self.loaded_image.clone_from(&config.preview.image);
            self.view.borrow_mut().image = config.preview.image.as_deref().and_then(load);
        }
        let mut view = self.view.borrow_mut();
        view.overlay = surface;
        view.size = size;
        view.anchor = config.placement.anchor;
        view.margin = margin;
        view.backdrop = config.preview.backdrop;
        let unreadable = view.backdrop == Backdrop::Image && view.image.is_none();
        drop(view);
        self.source.set_label(if unreadable {
            "The picture cannot be read"
        } else if live {
            "Live FPS"
        } else {
            "Sample FPS"
        });
        match config.preview.backdrop {
            Backdrop::Light => self.stack.add_css_class("light"),
            _ => self.stack.remove_css_class("light"),
        }
        for (button, backdrop) in
            self.backdrops
                .iter()
                .zip([Backdrop::Dark, Backdrop::Light, Backdrop::Image])
        {
            button.set_active(config.preview.backdrop == backdrop);
        }
        for (anchor, marker) in &self.markers {
            marker.set_active(*anchor == config.placement.anchor);
        }
        // The named monitor, else the primary one.
        let wanted = config.placement.monitor.clone().or_else(primary_monitor);
        let chosen = self.screens.iter().position(|s| s.0 == wanted).unwrap_or(0);
        for (i, (_, button)) in self.screens.iter().enumerate() {
            button.set_active(i == chosen);
        }
        self.background.queue_draw();
        self.front.queue_draw();
    }
}

fn marker(anchor: Anchor, sender: &Sender) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    button.add_css_class("marker");
    let square = vbox("square");
    square.set_halign(gtk::Align::Center);
    square.set_valign(gtk::Align::Center);
    button.set_child(Some(&square));
    spoken(&button, &format!("Place at the {}", anchor_name(anchor)));
    button.set_tooltip_text(Some(anchor_name(anchor)));
    {
        let sender = sender.clone();
        button.connect_clicked(move |_| sender.input(Msg::Anchor(anchor)));
    }
    let keys = gtk::EventControllerKey::new();
    let sender = sender.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let direction = match key {
            gdk::Key::Left => (-1, 0),
            gdk::Key::Right => (1, 0),
            gdk::Key::Up => (0, -1),
            gdk::Key::Down => (0, 1),
            _ => return glib::Propagation::Proceed,
        };
        sender.input(Msg::Step(anchor, direction));
        glib::Propagation::Stop
    });
    button.add_controller(keys);
    button
}

impl Stage {
    /// Move from the focused marker with an arrow key.
    pub fn step(&self, from: Anchor, direction: (i32, i32)) -> Anchor {
        let to = step(from, direction);
        if let Some((_, marker)) = self.markers.iter().find(|m| m.0 == to) {
            // Set first, so that the focus ring knows the overlay is there.
            marker.set_active(true);
            marker.grab_focus();
        }
        to
    }
}

/// The end of the history that is `span_ms` long.
fn newest(intervals: &[f32], span_ms: f32) -> Vec<f32> {
    let mut total = 0.0;
    let count = intervals
        .iter()
        .rev()
        .take_while(|&&d| {
            total += d;
            total <= span_ms
        })
        .count();
    intervals[intervals.len() - count..].to_vec()
}

/// Made-up frame data until something is measured; CPU and GPU readings are
/// always real.
pub fn sample() -> Data {
    let intervals_ms = (0..1450)
        .map(|i| match i % 310 {
            140 => 19.0,
            _ => 7.4 + (i * 37 % 11) as f32 * 0.04,
        })
        .collect();
    Data {
        reading: Some(Reading {
            fps: 132.0,
            frametime_ms: 7.6,
            low_1pct_fps: 96.0,
        }),
        average_fps: Some(128.0),
        intervals_ms,
        ..Data::default()
    }
}

/// Sample frame data replaced by a running measurement's.
pub fn measured(data: &mut Data, status: &str) -> bool {
    let Some((reading, average, intervals)) = stats::decode(status) else {
        return false;
    };
    data.reading = Some(reading);
    data.average_fps = Some(average);
    data.intervals_ms = intervals;
    true
}

/// A cairo picture from premultiplied RGBA.
fn surface(rgba: &[u8], width: i32, height: i32) -> Option<cairo::ImageSurface> {
    let mut data = rgba.to_vec();
    // Cairo wants BGRA.
    for p in data.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, width, height, width * 4).ok()
}

fn load(path: &std::path::Path) -> Option<cairo::ImageSurface> {
    let texture = gdk::Texture::from_filename(path).ok()?;
    let (width, height) = (texture.width(), texture.height());
    let mut data = vec![0; width as usize * height as usize * 4];
    // The download format is cairo's own.
    texture.download(&mut data, width as usize * 4);
    cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, width, height, width * 4).ok()
}

fn draw_background(
    view: &View,
    cr: &cairo::Context,
    width: f64,
    height: f64,
) -> Result<(), cairo::Error> {
    let gray = |v: u8| f64::from(v) / 255.0;
    let (ground, dot) = match view.backdrop {
        Backdrop::Light => ((0xD9, 0xD9, 0xD6), (0xB9, 0xB9, 0xB5)),
        _ => ((0x1B, 0x1B, 0x1B), (0x30, 0x30, 0x30)),
    };
    rounded(cr, 0.0, 0.0, width, height, 7.0);
    cr.clip();
    cr.set_source_rgb(gray(ground.0), gray(ground.1), gray(ground.2));
    cr.paint()?;
    if view.backdrop == Backdrop::Image
        && let Some(image) = &view.image
    {
        // Cover the whole stage, cropping what sticks out.
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let k = (width / w).max(height / h);
        cr.translate((width - w * k) / 2.0, (height - h * k) / 2.0);
        cr.scale(k, k);
        cr.set_source_surface(image, 0.0, 0.0)?;
        return cr.paint();
    }
    cr.set_source_rgb(gray(dot.0), gray(dot.1), gray(dot.2));
    let mut y = 10.0;
    while y < height {
        let mut x = 10.0;
        while x < width {
            cr.new_sub_path();
            cr.arc(x, y, 1.0, 0.0, std::f64::consts::TAU);
            x += 20.0;
        }
        y += 20.0;
    }
    cr.fill()
}

/// `ring`: the marker under the overlay has the keyboard.
fn draw_overlay(
    view: &View,
    ring: bool,
    cr: &cairo::Context,
    width: i32,
    height: i32,
) -> Result<(), cairo::Error> {
    let Some(overlay) = &view.overlay else {
        return Ok(());
    };
    let (ow, oh) = view.size;
    if oh < 2.0 {
        return Ok(());
    }
    // Shrunk only if it would not fit.
    let zoom = (f64::from(width - 16) / ow)
        .min(f64::from(height - 16) / oh)
        .clamp(0.1, 1.0);
    let size = ((ow * zoom).round() as i32, (oh * zoom).round() as i32);
    let margin = view
        .margin
        .min((width - size.0) / 2)
        .min((height - size.1) / 2);
    let (x, y) = position((width, height), size, view.anchor, margin);
    cr.save()?;
    cr.translate(x.into(), y.into());
    cr.scale(zoom, zoom);
    cr.set_source_surface(overlay, 0.0, 0.0)?;
    cr.paint()?;
    cr.restore()?;
    if ring {
        rounded(
            cr,
            f64::from(x) - 3.0,
            f64::from(y) - 3.0,
            f64::from(size.0) + 6.0,
            f64::from(size.1) + 6.0,
            8.0,
        );
        let v = if view.backdrop == Backdrop::Light {
            0.0
        } else {
            1.0
        };
        cr.set_source_rgb(v, v, v);
        cr.set_line_width(2.0);
        cr.stroke()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_walk_the_edges() {
        assert_eq!(step(Anchor::TopLeft, (1, 0)), Anchor::Top);
        assert_eq!(step(Anchor::Left, (1, 0)), Anchor::Right);
        assert_eq!(step(Anchor::Top, (0, 1)), Anchor::Bottom);
        assert_eq!(step(Anchor::TopLeft, (-1, 0)), Anchor::TopLeft);
    }

    #[test]
    fn the_graph_history_is_cut_to_its_span() {
        assert_eq!(newest(&[5.0, 4.0, 3.0, 2.0], 6.0), [3.0, 2.0]);
        assert_eq!(newest(&[5.0], 6.0), [5.0]);
        assert!(newest(&[], 6.0).is_empty());
    }
}
