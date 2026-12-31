//! The live 1:1 preview, drawn by the same renderer as the overlay.

use relm4::ComponentSender;
use relm4::gtk::{self, gdk, glib, prelude::*};

use super::{Msg, Settings, label, tile};
use crate::config::Config;
use crate::render::{Data, Renderer};
use crate::sensors::Sensors;
use crate::stats::Reading;

pub struct Canvas {
    pub tile: gtk::Box,
    backdrop: gtk::Box,
    picture: gtk::Picture,
    renderer: Renderer,
    sensors: Sensors,
    data: Data,
}

impl Canvas {
    pub fn new(sender: &ComponentSender<Settings>) -> Self {
        let tile = tile("");
        let picture = gtk::Picture::builder()
            .can_shrink(false)
            .content_fit(gtk::ContentFit::ScaleDown)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .alternative_text("Overlay preview")
            .build();
        let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        backdrop.add_css_class("canvas");
        backdrop.add_css_class("dark");
        backdrop.set_vexpand(true);
        picture.set_vexpand(true);
        backdrop.append(&picture);
        tile.append(&backdrop);

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let dark = gtk::ToggleButton::with_label("Dark");
        let light = gtk::ToggleButton::with_label("Light");
        light.set_group(Some(&dark));
        dark.set_active(true);
        let sender = sender.clone();
        light.connect_toggled(move |b| sender.input(Msg::Light(b.is_active())));
        let image = gtk::Button::with_label("Image");
        image.set_sensitive(false);
        bar.append(&dark);
        bar.append(&light);
        bar.append(&image);
        let sample = label("FPS: sample", "secondary");
        sample.set_hexpand(true);
        sample.set_xalign(1.0);
        bar.append(&sample);
        tile.append(&bar);

        // Made-up frame data; the CPU and GPU values are live.
        let intervals_ms = (0..430)
            .map(|i| match i {
                140 | 330 => 19.0,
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
            backdrop,
            picture,
            renderer: Renderer::new(),
            sensors: Sensors::new(),
            data,
        }
    }

    pub fn set_light(&self, light: bool) {
        let (add, remove) = if light {
            ("light", "dark")
        } else {
            ("dark", "light")
        };
        self.backdrop.remove_css_class(remove);
        self.backdrop.add_css_class(add);
    }

    /// Refresh the live values, then redraw.
    pub fn tick(&mut self, config: &Config, scale: i32) {
        self.data.sensors = self.sensors.sample(config.gpu);
        self.draw(config, scale);
    }

    pub fn draw(&mut self, config: &Config, scale: i32) {
        let pixmap = self
            .renderer
            .render(config, &self.data, scale as f32)
            .pixmap;
        let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
        let texture = gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from(pixmap.data()),
            width as usize * 4,
        );
        self.picture.set_paintable(Some(&texture));
    }
}
