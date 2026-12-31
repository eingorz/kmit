//! The FPS scale: a marker for each limit, dragged, moved with the arrow keys
//! or opened to type a value.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk::{self, gdk, glib, prelude::*};

use super::Msg;
use super::widgets::{Quiet, Sender, label, spoken, vbox};
use crate::config::{Config, Style};
use crate::render::parse_color;

/// Width of a marker.
const MARKER: i32 = 36;
/// The scale ends here unless a limit is higher.
const TOP: f64 = 144.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Limit {
    Bad,
    Warn,
}

struct State {
    style: Style,
    fps: Option<f64>,
    /// FPS at the right end.
    top: f64,
    dragging: Option<Limit>,
}

impl State {
    fn value(&self, limit: Limit) -> f64 {
        match limit {
            Limit::Bad => self.style.bad_below,
            Limit::Warn => self.style.warn_below,
        }
    }

    /// Whole frames, and the limits do not cross.
    fn clamp(&self, limit: Limit, value: f64) -> f64 {
        let value = value.round().clamp(0.0, 1000.0);
        match limit {
            Limit::Bad => value.min(self.style.warn_below),
            Limit::Warn => value.max(self.style.bad_below),
        }
    }
}

fn send(sender: &Sender, state: &State, limit: Limit, value: f64, key: &'static str) {
    let value = state.clamp(limit, value);
    if value == state.value(limit) {
        return;
    }
    sender.input(Msg::edit(key, move |c: &mut Config| match limit {
        Limit::Bad => c.style.bad_below = value,
        Limit::Warn => c.style.warn_below = value,
    }));
}

struct Marker {
    limit: Limit,
    button: gtk::MenuButton,
    number: gtk::Label,
    spin: gtk::SpinButton,
}

pub struct Thresholds {
    pub cell: gtk::Box,
    stack: gtk::Overlay,
    area: gtk::DrawingArea,
    state: Rc<RefCell<State>>,
    markers: [Marker; 2],
    /// The current FPS under the scale.
    now: gtk::Label,
}

impl Thresholds {
    pub fn new(quiet: &Quiet, sender: &Sender) -> Self {
        let cell = vbox("cell");
        cell.add_css_class("thresholds");
        cell.append(&label("FPS colour", "heading"));

        let state = Rc::new(RefCell::new(State {
            style: Style::default(),
            fps: None,
            top: TOP,
            dragging: None,
        }));
        let area = gtk::DrawingArea::builder()
            .content_height(76)
            .hexpand(true)
            .build();
        {
            let state = state.clone();
            area.set_draw_func(move |_, cr, width, _| {
                let _ = draw(&state.borrow(), cr, width.into());
            });
        }
        let stack = gtk::Overlay::new();
        stack.add_css_class("scale");
        stack.set_child(Some(&area));

        let markers = [
            (Limit::Bad, "Critical below"),
            (Limit::Warn, "Warning below"),
        ]
        .map(|(limit, title)| marker(limit, title, &state, quiet, sender));
        for marker in &markers {
            stack.add_overlay(&marker.button);
        }
        let now = label("", "mono");
        now.add_css_class("dim");
        now.set_xalign(0.5);
        now.set_can_target(false);
        stack.add_overlay(&now);
        {
            let state = state.clone();
            let buttons = markers.each_ref().map(|m| m.button.clone());
            stack.connect_get_child_position(move |stack, child| {
                let state = state.borrow();
                if !child.is::<gtk::MenuButton>() {
                    let width = child.measure(gtk::Orientation::Horizontal, -1).1;
                    let height = child.measure(gtk::Orientation::Vertical, width).1;
                    let at = (state.fps.unwrap_or(0.0) / state.top).clamp(0.0, 1.0);
                    let x = (at * f64::from(stack.width())).round() as i32 - width / 2;
                    let x = x.clamp(0, (stack.width() - width).max(0));
                    return Some(gdk::Rectangle::new(x, 50, width, height));
                }
                let limit = if *child == buttons[0] {
                    Limit::Bad
                } else {
                    Limit::Warn
                };
                let at = (state.value(limit) / state.top).clamp(0.0, 1.0);
                let x = (at * f64::from(stack.width())).round() as i32 - MARKER / 2;
                let height = child.measure(gtk::Orientation::Vertical, -1).1;
                Some(gdk::Rectangle::new(x, 0, MARKER, height))
            });
        }
        drag(&stack, &state, sender);
        cell.append(&stack);

        let note = label(
            "The number stays white until FPS drops below a marker. Drag the markers to set \
             your limits, or click one to type it.",
            "note",
        );
        note.set_wrap(true);
        note.set_max_width_chars(40);
        cell.append(&note);
        Self {
            cell,
            stack,
            area,
            state,
            markers,
            now,
        }
    }

    pub fn sync(&self, config: &Config) {
        let mut state = self.state.borrow_mut();
        state.style = config.style.clone();
        // Not while dragging, or the scale would run away under the pointer.
        if state.dragging.is_none() {
            let highest = state.style.warn_below.max(state.style.bad_below);
            state.top = TOP.max((highest * 1.25).ceil());
        }
        let values = self.markers.each_ref().map(|m| state.value(m.limit));
        drop(state);
        for (marker, value) in self.markers.iter().zip(values) {
            marker.number.set_label(&format!("{value:.0}"));
            marker.spin.set_value(value);
            let title = match marker.limit {
                Limit::Bad => "Critical below",
                Limit::Warn => "Warning below",
            };
            spoken(
                &marker.button,
                &format!("{title} {value:.0} FPS. Arrow keys change it, Enter types it."),
            );
        }
        self.stack.queue_allocate();
        self.area.queue_draw();
    }

    pub fn show_fps(&self, fps: Option<f64>) {
        self.state.borrow_mut().fps = fps;
        let text = fps.map_or(String::new(), |f| format!("{f:.0}"));
        self.now.set_label(&text);
        self.stack.queue_allocate();
        self.area.queue_draw();
    }
}

fn marker(
    limit: Limit,
    title: &str,
    state: &Rc<RefCell<State>>,
    quiet: &Quiet,
    sender: &Sender,
) -> Marker {
    let number = label("", "mono");
    number.set_xalign(0.5);
    let line = vbox("line");
    line.set_halign(gtk::Align::Center);
    let content = vbox("");
    content.append(&number);
    content.append(&line);
    let button = gtk::MenuButton::new();
    button.add_css_class("marker");
    button.set_child(Some(&content));
    button.set_cursor_from_name(Some("ew-resize"));

    let spin = gtk::SpinButton::with_range(0.0, 1000.0, 1.0);
    spin.set_width_chars(4);
    spoken(&spin, &format!("{title}, FPS"));
    {
        let (state, quiet, sender) = (state.clone(), quiet.clone(), sender.clone());
        spin.connect_value_changed(move |spin| {
            if !quiet.get() {
                send(&sender, &state.borrow(), limit, spin.value(), "limit");
            }
        });
    }
    let popover = gtk::Popover::new();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&label(title, ""));
    content.append(&spin);
    popover.set_child(Some(&content));
    {
        // Enter takes the value and closes.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (spin_weak, popover) = (spin.downgrade(), popover.downgrade());
        keys.connect_key_pressed(move |_, key, _, _| {
            if !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
                return glib::Propagation::Proceed;
            }
            if let (Some(spin), Some(popover)) = (spin_weak.upgrade(), popover.upgrade()) {
                spin.update();
                popover.popdown();
            }
            glib::Propagation::Stop
        });
        spin.add_controller(keys);
    }
    button.set_popover(Some(&popover));

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (state, sender, popover) = (state.clone(), sender.clone(), popover.clone());
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if modifiers.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            // The keys belong to the text field while it is open.
            if popover.is_visible() {
                return glib::Propagation::Proceed;
            }
            let step = match key {
                gdk::Key::Left | gdk::Key::Down => -1.0,
                gdk::Key::Right | gdk::Key::Up => 1.0,
                gdk::Key::Page_Down => -10.0,
                gdk::Key::Page_Up => 10.0,
                _ => return glib::Propagation::Proceed,
            };
            let state = state.borrow();
            send(&sender, &state, limit, state.value(limit) + step, "limit");
            glib::Propagation::Stop
        });
    }
    button.add_controller(keys);
    Marker {
        limit,
        button,
        number,
        spin,
    }
}

fn drag(stack: &gtk::Overlay, state: &Rc<RefCell<State>>, sender: &Sender) {
    let drag = gtk::GestureDrag::new();
    // Ahead of the marker's own click.
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let held = Rc::new(std::cell::Cell::new(None::<Limit>));
    {
        let (state, held) = (state.clone(), held.clone());
        drag.connect_drag_begin(move |gesture, x, y| {
            let state = state.borrow();
            let width = f64::from(gesture.widget().map_or(0, |w| w.width()));
            let distance = |l: Limit| (state.value(l) / state.top * width - x).abs();
            let (bad, warn) = (distance(Limit::Bad), distance(Limit::Warn));
            // Two markers on one spot: the side of the pointer decides.
            let near = if bad < warn || (bad == warn && x < state.value(Limit::Bad)) {
                (Limit::Bad, bad)
            } else {
                (Limit::Warn, warn)
            };
            held.set((near.1 <= f64::from(MARKER) / 2.0 && y < 40.0).then_some(near.0));
        });
    }
    {
        let (state, held, sender) = (state.clone(), held.clone(), sender.clone());
        drag.connect_drag_update(move |gesture, dx, _| {
            let (Some(limit), Some((start, _))) = (held.get(), gesture.start_point()) else {
                return;
            };
            if state.borrow().dragging.is_none() {
                // A small wobble is still a click.
                if dx.abs() < 4.0 {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                state.borrow_mut().dragging = Some(limit);
            }
            let Some(width) = gesture.widget().map(|w| w.width()) else {
                return;
            };
            let state = state.borrow();
            let value = (start + dx) / f64::from(width.max(1)) * state.top;
            send(&sender, &state, limit, value, "drag");
        });
    }
    let (state, sender) = (state.clone(), sender.clone());
    drag.connect_drag_end(move |_, _, _| {
        if state.borrow_mut().dragging.take().is_some() {
            sender.input(Msg::DragEnd);
        }
    });
    stack.add_controller(drag);
}

fn draw(state: &State, cr: &gtk::cairo::Context, width: f64) -> Result<(), gtk::cairo::Error> {
    let at = |fps: f64| (fps / state.top).clamp(0.0, 1.0) * width;
    let color = |hex: &str| {
        let c = parse_color(hex);
        cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
    };
    let (bad, warn) = (at(state.style.bad_below), at(state.style.warn_below));
    for (from, to, hex) in [
        (0.0, bad, state.style.bad_color.as_str()),
        (bad, warn, &state.style.warn_color),
        (warn, width, "#EDEDED"),
    ] {
        // A gap of 3 px between the parts.
        let right = if to < width { to - 1.5 } else { to };
        let left = if from > 0.0 { from + 1.5 } else { from };
        if right > left {
            color(hex);
            cr.rectangle(left, 26.0, right - left, 6.0);
            cr.fill()?;
        }
    }
    if let Some(fps) = state.fps {
        let x = at(fps).round();
        color("#A1A1A1");
        cr.rectangle(x.min(width - 1.0), 40.0, 1.0, 8.0);
        cr.fill()?;
    }
    Ok(())
}
