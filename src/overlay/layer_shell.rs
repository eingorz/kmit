//! `zwlr_layer_shell_v1` overlay layer (KDE, Hyprland, niri, Sway).

use anyhow::{Context, Result, bail};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor as Edge, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler,
            LayerSurface, LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use tiny_skia::Pixmap;
use wayland_client::{
    Connection, EventQueue, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_shm, wl_surface},
};

use super::Overlay;
use crate::config::{Anchor, Placement};

pub struct LayerOverlay {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
}

struct State {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    surface: Option<Surface>,
    scale: i32,
}

struct Surface {
    layer: LayerSurface,
    monitor: Option<String>,
    configured: bool,
}

impl LayerOverlay {
    /// Fails on compositors without layer-shell.
    pub fn new() -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let shm = Shm::bind(&globals, &qh)?;
        let mut state = State {
            registry: RegistryState::new(&globals),
            outputs: OutputState::new(&globals, &qh),
            compositor: CompositorState::bind(&globals, &qh)?,
            layer_shell: LayerShell::bind(&globals, &qh)?,
            pool: SlotPool::new(256 * 1024, &shm)?,
            shm,
            surface: None,
            scale: 1,
        };
        // Learn the output names and scales.
        queue.roundtrip(&mut state)?;
        state.scale = state
            .outputs
            .outputs()
            .filter_map(|o| state.outputs.info(&o))
            .map(|i| i.scale_factor)
            .next()
            .unwrap_or(1);
        Ok(Self { conn, queue, state })
    }

    fn create_surface(&mut self, monitor: Option<&str>) -> Result<()> {
        let qh = self.queue.handle();
        let state = &mut self.state;
        // Without a match the compositor picks the output.
        let output = monitor.and_then(|name| {
            state.outputs.outputs().find(|o| {
                state
                    .outputs
                    .info(o)
                    .is_some_and(|i| i.name.as_deref() == Some(name))
            })
        });
        let surface = state.compositor.create_surface(&qh);
        let layer = state.layer_shell.create_layer_surface(
            &qh,
            surface,
            Layer::Overlay,
            Some("kmit"),
            output.as_ref(),
        );
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Do not get pushed around by panels, and reserve no space.
        layer.set_exclusive_zone(-1);
        // An empty input region lets every click through.
        let region = Region::new(&state.compositor)?;
        layer.set_input_region(Some(region.wl_region()));
        state.surface = Some(Surface {
            layer,
            monitor: monitor.map(str::to_owned),
            configured: false,
        });
        Ok(())
    }
}

fn edges(anchor: Anchor) -> Edge {
    use Anchor::*;
    match anchor {
        TopLeft => Edge::TOP | Edge::LEFT,
        Top => Edge::TOP,
        TopRight => Edge::TOP | Edge::RIGHT,
        Left => Edge::LEFT,
        Right => Edge::RIGHT,
        BottomLeft => Edge::BOTTOM | Edge::LEFT,
        Bottom => Edge::BOTTOM,
        BottomRight => Edge::BOTTOM | Edge::RIGHT,
    }
}

impl Overlay for LayerOverlay {
    fn scale(&self) -> f32 {
        self.state.scale as f32
    }

    fn show(&mut self, pixmap: &Pixmap, placement: &Placement) -> Result<()> {
        let monitor = placement.monitor.as_deref();
        if self
            .state
            .surface
            .as_ref()
            .is_none_or(|s| s.monitor.as_deref() != monitor)
        {
            self.state.surface = None;
            self.create_surface(monitor)?;
        }
        let scale = self.state.scale.max(1) as u32;
        let (width, height) = (
            pixmap.width().div_ceil(scale),
            pixmap.height().div_ceil(scale),
        );
        let Some(surface) = &self.state.surface else {
            bail!("no layer surface");
        };
        let layer = &surface.layer;
        layer.set_anchor(edges(placement.anchor));
        let m = placement.margin;
        layer.set_margin(m, m, m, m);
        layer.set_size(width, height);
        if !surface.configured {
            layer.commit();
            self.queue.roundtrip(&mut self.state)?;
        }

        let state = &mut self.state;
        let Some(surface) = &state.surface else {
            return Ok(()); // closed meanwhile; recreated next time
        };
        if !surface.configured {
            return Ok(());
        }
        let (bw, bh) = (width * scale, height * scale);
        let (buffer, canvas) = state.pool.create_buffer(
            bw as i32,
            bh as i32,
            bw as i32 * 4,
            wl_shm::Format::Argb8888,
        )?;
        canvas.fill(0);
        let rows = canvas.chunks_mut(bw as usize * 4);
        for (out, row) in rows.zip(pixmap.data().chunks(pixmap.width() as usize * 4)) {
            for (o, p) in out
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(row.as_chunks::<4>().0)
            {
                *o = [p[2], p[1], p[0], p[3]];
            }
        }
        let wl = surface.layer.wl_surface();
        wl.set_buffer_scale(scale as i32);
        buffer.attach_to(wl).context("cannot attach the buffer")?;
        wl.damage_buffer(0, 0, bw as i32, bh as i32);
        surface.layer.commit();
        self.conn.flush()?;
        Ok(())
    }

    fn hide(&mut self) -> Result<()> {
        // Dropping the surface destroys it; `show` makes a new one.
        self.state.surface = None;
        self.conn.flush()?;
        Ok(())
    }

    fn room(&mut self, placement: &Placement) -> Option<f32> {
        // Without a named monitor the compositor chooses, so take the
        // narrowest.
        let outputs = &self.state.outputs;
        let infos: Vec<_> = outputs.outputs().filter_map(|o| outputs.info(&o)).collect();
        let width = |i: &smithay_client_toolkit::output::OutputInfo| i.logical_size.map(|s| s.0);
        let named = infos
            .iter()
            .find(|i| placement.monitor.is_some() && i.name == placement.monitor);
        let width = match named {
            Some(info) => width(info),
            None => infos.iter().filter_map(width).min(),
        }?;
        Some(((width - 2 * placement.margin.max(0)) * self.state.scale.max(1)) as f32)
    }

    fn pump(&mut self) -> Result<()> {
        self.queue.dispatch_pending(&mut self.state)?;
        self.conn.flush()?;
        // Non-blocking: an empty socket is not an error worth reporting.
        if let Some(guard) = self.conn.prepare_read() {
            let _ = guard.read();
        }
        self.queue.dispatch_pending(&mut self.state)?;
        Ok(())
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.scale = factor;
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.surface = None;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(surface) = &mut self.surface {
            surface.configured = true;
        }
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

smithay_client_toolkit::delegate_registry!(State);
smithay_client_toolkit::delegate_dispatch2!(State);
