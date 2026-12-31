# Design

Kmit answers one question, "what frame rate is this window getting right now?",
for a program that is already running. MangoHud answers it better but has to be
loaded into the game before it starts.

## Measuring FPS

| Method | Touches the game | Verdict |
|---|---|---|
| Vulkan layer or `LD_PRELOAD` (MangoHud) | yes, needs a restart | no |
| eBPF probes on driver functions | patches the game's code, needs root | no, anticheat risk |
| ScreenCast portal and PipeWire | no | **used** |

The compositor produces a stream frame when the window commits new content.
Kmit reads each frame's presentation timestamp from `SPA_META_Header`, returns
the buffer immediately and never looks at the pixels. It requests DMA-BUF so
that the picture is not copied to main memory, and hides the cursor, which would
otherwise cause extra frames.

Mutter limits window streams to 60 FPS unless the consumer negotiates
`maxFramerate`; the value `0/1` disables the limit.

```
portal (ashpd) → PipeWire → frame statistics ┐
NVML / sysfs, /proc, hwmon ──────────────────┼→ renderer → layer-shell | XWayland
config.toml (watched) ───────────────────────┘
```

### What the method cannot do

| Limit | Consequence |
|---|---|
| Only frames that reach the compositor are seen | a game rendering faster than the screen shows is undercounted |
| Timestamps are the compositor's, not the game's | frametime graph and 1% low include compositor jitter |
| The portal gives no process ID and no window position | CPU and GPU readings are system wide; the overlay is placed on a monitor |
| Every frame is copied on the GPU | some cost, growing with resolution and frame rate; not measured |
| The compositor decides how streams behave | each desktop needs its own test |

A window that is not redrawing shows `–`, not 0.

## Measurements

GNOME, RTX 5070 Ti, `vkcube` at 2560×1440 on a 180 Hz monitor,
`maxFramerate 0/1`, DMA-BUF, no lost buffers. No overlay was drawn during the
comparison. The table is in the [README](../README.md#compared-with-mangohud).

- A control run with `maxFramerate 60/1` while the window drew 180 FPS gave
  59.97.
- At 120 FPS MangoHud saw a 99th percentile frametime of 8.4 ms and Kmit
  11.7 ms. Compositor delays produce long and short interval pairs (for example
  37 and 1 ms) and sometimes merge two frames. Kmit never receives the game's
  commit time, so there is no honest correction. This is why 1% low is marked
  approximate and is in no preset.
- No correction factor is applied to FPS above the refresh rate.
- Capture alone used at most 0.2 % of one CPU core.
- The overlay was visible over a fullscreen Wayland window and passed 3 of 3
  clicks through.

## Overlay

Compositors with layer-shell get a surface on the `overlay` layer. GNOME has no
layer-shell, so there Kmit uses an XWayland override-redirect window, which
Mutter keeps above fullscreen windows. In both cases the input region is empty.
An external overlay probably stops the compositor from scanning a fullscreen
game out directly; the effect has not been measured.

## Settings

The settings window is one screen of tiles. The largest is the overlay itself,
drawn at 1:1 by the same renderer as over the game, so the preview cannot drift
from the result. Rows are selected, reordered and removed there; the tile beside
it shows only the options of the selection.

- There is no Save button. Each change replaces `config.toml` atomically and
  `Ctrl+Z` undoes it. The running overlay compares the file's content, so no
  write is missed.
- Changing the rows of a built-in preset produces `Custom`; the preset itself
  stays as it was.
- A config file that cannot be read is kept as `config.toml.bak` before it is
  replaced. A running overlay keeps the last good settings.
- The window is plain GTK 4 without libadwaita, so it looks the same on every
  desktop. It is dark only.

Visual rules: background `#0A0B0D`, tiles `#111316`, 1 px lines `#22252A`, text
`#E8E9EB` and `#8C9199`, one accent `#8FB4D9` for selection, focus and the on
state. No gradients, glows or shadows. In a narrow window the tiles stack, with
the preview first.

## Source layout

| Path | Contents |
|---|---|
| `src/capture.rs`, `src/dmabuf.rs` | portal, PipeWire format negotiation |
| `src/stats.rs` | FPS, frametime, 1% low |
| `src/sensors/` | NVIDIA, AMD, Intel, CPU and memory; a missing value is hidden |
| `src/render.rs` | draws the overlay |
| `src/overlay/` | the two display backends |
| `src/config.rs` | the config file and presets |
| `src/settings/` | the settings window |
| `src/tray.rs`, `src/ipc.rs` | tray icon; the socket behind `kmit stop` |

## Not included

FPS limiting, CSV logging, per-game CPU use (no process ID from the portal) and
CPU power (needs root).
