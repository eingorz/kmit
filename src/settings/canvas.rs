//! The live 1:1 preview, drawn by the same renderer as the overlay. A click
//! selects a row; rows are dragged by the handle or moved with Alt+Up/Down.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk::{self, cairo, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Sender, label, named, tile};
use crate::config::{Backdrop, Config, Metric};
use crate::render::{Data, Renderer};
use crate::sensors::Sensors;
use crate::stats::{self, Reading};

/// Room around the overlay, also for the drag handle.
const MARGIN: f64 = 32.0;
const MIN_HEIGHT: f64 = 264.0;

/// What the drawing area shows, shared with its draw and input handlers.
#[derive(Default)]
struct View {
    overlay: Option<cairo::ImageSurface>,
    /// Overlay size and row extents in logical pixels.
    size: (f64, f64),
    rows: Vec<Option<(f64, f64)>>,
    selected: Option<usize>,
    backdrop: Backdrop,
    image: Option<cairo::ImageSurface>,
    /// Where the overlay was last drawn: left, top and zoom.
    origin: (f64, f64, f64),
}

impl View {
    fn row_at(&self, y: f64) -> Option<usize> {
        let (_, top, zoom) = self.origin;
        let y = (y - top) / zoom;
        self.rows
            .iter()
            .position(|r| r.is_some_and(|(t, h)| y >= t - 2.0 && y < t + h + 2.0))
    }

    fn visible(&self) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| self.rows[i].is_some())
            .collect()
    }
}

pub struct Canvas {
    pub tile: gtk::Box,
    area: gtk::DrawingArea,
    view: Rc<RefCell<View>>,
    renderer: Renderer,
    pub sensors: Sensors,
    data: Data,
    /// Frame data of a running measurement, if there is one.
    live: Option<(Reading, f64, Vec<f32>)>,
    source: gtk::Label,
    backdrops: [gtk::ToggleButton; 3],
    loaded_image: Option<PathBuf>,
}

impl Canvas {
    pub fn new(sender: &Sender) -> Self {
        let tile = tile();
        let view = Rc::new(RefCell::new(View::default()));
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .content_height(MIN_HEIGHT as i32)
            .build();
        area.add_css_class("canvas");
        named(&area, "canvas", "Overlay preview");
        {
            let view = view.clone();
            area.set_draw_func(move |_, cr, width, height| {
                // A failed draw leaves the preview blank until the next one.
                let _ = draw(&mut view.borrow_mut(), cr, width.into(), height.into());
            });
        }
        pointer(&area, &view, sender);
        keyboard(&area, &view, sender);
        tile.append(&area);

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let backdrops = [
            (Backdrop::Dark, "Dark"),
            (Backdrop::Light, "Light"),
            (Backdrop::Image, "Image"),
        ]
        .map(|(backdrop, name)| {
            let button = gtk::ToggleButton::with_label(name);
            named(&button, name, &format!("{name} background"));
            let sender = sender.clone();
            button.connect_clicked(move |_| sender.input(Msg::Backdrop(backdrop)));
            bar.append(&button);
            button
        });
        backdrops[2].set_tooltip_text(Some("Choose again to pick another picture"));
        let source = label("", "secondary");
        source.set_hexpand(true);
        source.set_xalign(1.0);
        bar.append(&source);
        tile.append(&bar);

        // Made-up frame data; the CPU and GPU values are live.
        let intervals_ms = (0..1450)
            .map(|i| match i % 310 {
                140 => 19.0,
                _ => 6.8 + (i * 37 % 11) as f32 * 0.04,
            })
            .collect();
        let data = Data {
            reading: Some(Reading {
                fps: 144.0,
                frametime_ms: 6.9,
                low_1pct_fps: 118.0,
            }),
            average_fps: Some(141.0),
            intervals_ms,
            ..Data::default()
        };
        Self {
            tile,
            area,
            view,
            renderer: Renderer::new(),
            sensors: Sensors::new(),
            data,
            live: None,
            source,
            backdrops,
            loaded_image: None,
        }
    }

    pub fn grab_focus(&self) {
        self.area.grab_focus();
    }

    /// Refresh the live values, then redraw.
    pub fn tick(&mut self, config: &Config, selected: Option<usize>) {
        self.data.sensors = self.sensors.sample(config.gpu);
        self.live = crate::ipc::status().as_deref().and_then(stats::decode);
        self.draw(config, selected);
    }

    pub fn draw(&mut self, config: &Config, selected: Option<usize>) {
        let mut data = self.data.clone();
        if let Some((reading, average, intervals)) = &self.live {
            data.reading = Some(*reading);
            data.average_fps = Some(*average);
            data.intervals_ms.clone_from(intervals);
        }
        self.source.set_label(if self.live.is_some() {
            "FPS: live"
        } else {
            "FPS: sample"
        });
        data.intervals_ms = newest(&data.intervals_ms, config.graph.span_ns() as f32 / 1e6);

        let scale = self.area.scale_factor().max(1);
        let rendered = self.renderer.render(config, &data, scale as f32);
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
        self.area
            .set_content_height((size.1 + 2.0 * MARGIN).max(MIN_HEIGHT) as i32);

        if config.preview.image != self.loaded_image {
            self.loaded_image.clone_from(&config.preview.image);
            self.view.borrow_mut().image = config.preview.image.as_deref().and_then(load);
        }
        let mut view = self.view.borrow_mut();
        view.overlay = surface;
        view.size = size;
        view.rows = rendered
            .rows
            .iter()
            .map(|r| r.map(|(t, h)| (f64::from(t) / k, f64::from(h) / k)))
            .collect();
        view.selected = selected;
        view.backdrop = config.preview.backdrop;
        if view.backdrop == Backdrop::Image && view.image.is_none() {
            self.source.set_label("The picture cannot be read");
        }
        drop(view);
        for (button, backdrop) in
            self.backdrops
                .iter()
                .zip([Backdrop::Dark, Backdrop::Light, Backdrop::Image])
        {
            button.set_active(config.preview.backdrop == backdrop);
        }
        describe(&self.area, config, selected);
        self.area.queue_draw();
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

/// Tell screen readers what is selected.
fn describe(area: &gtk::DrawingArea, config: &Config, selected: Option<usize>) {
    let rows = config.active_rows();
    let text = match selected.and_then(|i| Some((i, rows.get(i)?))) {
        Some((i, row)) => {
            let names: Vec<&str> = row
                .iter()
                .map(|&m: &Metric| super::metric_name(m))
                .collect();
            format!(
                "Row {} of {} selected: {}",
                i + 1,
                rows.len(),
                names.join(", ")
            )
        }
        None => "No row selected. Up and Down select, Alt with them moves.".into(),
    };
    area.update_property(&[gtk::accessible::Property::Description(&text)]);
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

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn draw(view: &mut View, cr: &cairo::Context, width: f64, height: f64) -> Result<(), cairo::Error> {
    cr.save()?;
    rounded(cr, 0.5, 0.5, width - 1.0, height - 1.0, 6.0);
    cr.clip_preserve();
    let (r, g, b) = match view.backdrop {
        Backdrop::Light => (0xC9, 0xCD, 0xD3),
        _ => (0x1C, 0x20, 0x26),
    };
    cr.set_source_rgb(
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    cr.fill_preserve()?;
    if view.backdrop == Backdrop::Image
        && let Some(image) = &view.image
    {
        // Cover the whole canvas, cropping what sticks out.
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let k = (width / w).max(height / h);
        cr.save()?;
        cr.translate((width - w * k) / 2.0, (height - h * k) / 2.0);
        cr.scale(k, k);
        cr.set_source_surface(image, 0.0, 0.0)?;
        cr.paint()?;
        cr.restore()?;
    }
    // #22252A
    cr.set_source_rgb(0.133, 0.145, 0.165);
    cr.set_line_width(1.0);
    cr.stroke()?;
    cr.restore()?;

    let Some(overlay) = &view.overlay else {
        return Ok(());
    };
    let (ow, oh) = view.size;
    if oh < 2.0 {
        return Ok(());
    }
    let zoom = ((width - 2.0 * MARGIN) / ow).clamp(0.1, 1.0);
    let left = ((width - ow * zoom) / 2.0).round();
    let top = ((height - oh * zoom) / 2.0).round();
    view.origin = (left, top, zoom);
    cr.save()?;
    cr.translate(left, top);
    cr.scale(zoom, zoom);
    cr.set_source_surface(overlay, 0.0, 0.0)?;
    cr.paint()?;
    cr.restore()?;

    if let Some((t, h)) = view.selected.and_then(|i| *view.rows.get(i)?) {
        // Accent #8FB4D9.
        cr.set_source_rgb(0.561, 0.706, 0.851);
        cr.set_line_width(1.0);
        let (y, h) = ((top + t * zoom).round() - 1.5, (h * zoom).round() + 3.0);
        rounded(cr, left - 3.5, y, ow * zoom + 7.0, h, 3.0);
        cr.stroke()?;
        // The drag handle, six dots on a dark tab so that any backdrop works.
        let x = left + ow * zoom + 8.0;
        let middle = y + h / 2.0;
        rounded(cr, x, middle - 10.0, 14.0, 20.0, 3.0);
        cr.set_source_rgb(0.067, 0.075, 0.086);
        cr.fill()?;
        cr.set_source_rgb(0.561, 0.706, 0.851);
        for dx in [4.0, 8.0] {
            for dy in [-5.0, -1.0, 3.0] {
                cr.rectangle(x + dx, middle + dy, 2.0, 2.0);
            }
        }
        cr.fill()?;
    }
    Ok(())
}

fn pointer(area: &gtk::DrawingArea, view: &Rc<RefCell<View>>, sender: &Sender) {
    let drag = gtk::GestureDrag::new();
    // The row being dragged.
    let held = Rc::new(std::cell::Cell::new(None::<usize>));
    {
        let (view, held, sender) = (view.clone(), held.clone(), sender.clone());
        drag.connect_drag_begin(move |gesture, x, y| {
            if let Some(widget) = gesture.widget() {
                widget.grab_focus();
            }
            let view = view.borrow();
            let (left, _, zoom) = view.origin;
            // The overlay and the handle to its right.
            let inside = x >= left - 4.0 && x <= left + view.size.0 * zoom + 24.0;
            let row = if inside { view.row_at(y) } else { None };
            held.set(row);
            sender.input(Msg::Select(row));
        });
    }
    {
        let (view, held, sender) = (view.clone(), held.clone(), sender.clone());
        drag.connect_drag_update(move |gesture, _, dy| {
            let (Some(from), Some((_, start))) = (held.get(), gesture.start_point()) else {
                return;
            };
            let y = start + dy;
            let view = view.borrow();
            let Some(to) = view.row_at(y) else { return };
            let Some((top, height)) = view.rows[to] else {
                return;
            };
            // Only past the middle, or rows of unequal height would flicker.
            let (_, origin, zoom) = view.origin;
            let middle = origin + (top + height / 2.0) * zoom;
            if (to > from && y > middle) || (to < from && y < middle) {
                held.set(Some(to));
                sender.input(Msg::Move {
                    from,
                    to,
                    drag: true,
                });
            }
        });
    }
    let sender = sender.clone();
    drag.connect_drag_end(move |_, _, _| sender.input(Msg::DragEnd));
    area.add_controller(drag);
}

fn keyboard(area: &gtk::DrawingArea, view: &Rc<RefCell<View>>, sender: &Sender) {
    let keys = gtk::EventControllerKey::new();
    let (view, sender) = (view.clone(), sender.clone());
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let view = view.borrow();
        let visible = view.visible();
        let at = view
            .selected
            .and_then(|s| visible.iter().position(|&i| i == s));
        let step = |down: bool| match at {
            Some(at) if down => visible.get(at + 1).copied(),
            Some(at) => at.checked_sub(1).map(|i| visible[i]),
            None if down => visible.first().copied(),
            None => visible.last().copied(),
        };
        let message = match key {
            gdk::Key::Up | gdk::Key::Down => {
                let target = step(key == gdk::Key::Down);
                if modifiers.contains(gdk::ModifierType::ALT_MASK) {
                    view.selected.zip(target).map(|(from, to)| Msg::Move {
                        from,
                        to,
                        drag: false,
                    })
                } else {
                    target.map(|row| Msg::Select(Some(row)))
                }
            }
            gdk::Key::Escape => Some(Msg::Select(None)),
            gdk::Key::Delete | gdk::Key::BackSpace => Some(Msg::RemoveRow),
            _ => return glib::Propagation::Proceed,
        };
        if let Some(message) = message {
            sender.input(message);
        }
        glib::Propagation::Stop
    });
    area.add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graph_history_is_cut_to_its_span() {
        assert_eq!(newest(&[5.0, 4.0, 3.0, 2.0], 6.0), [3.0, 2.0]);
        assert_eq!(newest(&[5.0], 6.0), [5.0]);
        assert!(newest(&[], 6.0).is_empty());
    }
}
