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
portal (ashpd) or Mutter → PipeWire → frames ┐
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

## The focused window

The portal always asks which window. A shortcut pressed in a game should not,
so on GNOME `kmit toggle` uses Mutter's own `org.gnome.Mutter.ScreenCast`:
`CreateSession`, `RecordWindow` without a `window-id` (Mutter then takes the
focused one), `Start`, and the node from `PipeWireStreamAdded` on the default
PipeWire daemon. Format negotiation is the same as with the portal.

**It is not a public API** and can change or go away. Any error, no answer
within 1 s, or no agreed format within 2 s more opens the portal's picker. niri
implements the interface but may want a window id; nothing is done for it beyond
that fallback.

- Only `kmit toggle` does this. With plain `kmit`, the menu and "Pick window"
  the focused window is a menu or the settings. The application's "Show or Hide
  Overlay" action passes `--pick` for the same reason; the tray exists only
  while something is measured, so its entry only hides and shows.
- The settings window is never measured: while it has the focus it holds a lock
  on `kmit.focus` in `XDG_RUNTIME_DIR`, and a toggle then opens the picker.
- The focus is read before Kmit creates anything that could take it.
- Nothing says which window was taken; Mutter gives no title.

Tried on a headless Mutter 51.2 at 144 Hz with `vkcube`, limited by MangoHud:
100 FPS read 100.00 and 60 read 60.00, so the 60 FPS cap is off on this path
too. With vsync, `vkcube` ran at 144.5 FPS alone and 124.1 while captured, and
Kmit read 125: there the capture itself cost the game frames. This has not been
measured on a real screen.

## Averages, comparing and runs

**A static window.** A gap of 250 ms or more between two frames is a window
standing still, not a frame rate. It is left out of every average, of the length
of a run and of the time under the limit. A window that redraws less than four
times a second therefore counts as standing still; one that redraws a few times
more often than that, such as a spinner, counts as slow.

**Time under the limit** is judged over stretches of one second of drawing, not
frame by frame: compositor timestamps come in uneven pairs that would count half
the frames at a 60 FPS cap as under 60. The figure is therefore good to about a second at each
change of rate.

**Comparing.** `kmit compare` keeps the average as the baseline; again replaces
it; `kmit compare clear` removes it. The average is over the last 30 seconds of
drawing and needs 10. With fewer, no number is given and the overlay shows how
many seconds there are. There is one baseline, in
`~/.local/state/kmit/baseline.toml`, because the portal gives no game name. It
is kept until cleared; one saved by an earlier run is shown with its age.

The comparison takes the place of the average FPS line, if that is on, else it
is added at the end. The sign carries the direction; there is no colour.

**Runs.** A run ends when the window closes or Kmit is stopped. From 30 seconds
of drawing it is kept (the last 20, in `runs.toml`) and, unless switched off,
reported by one notification through `org.freedesktop.Notifications`. A failure
there is ignored. There is no 1% low in it, see below.

**One instance.** Commands reach the running instance through a unix socket in
`XDG_RUNTIME_DIR`; a lock file keeps two key presses from starting two. A toggle
while the picker is open does nothing.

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

The settings window is one surface divided by 1 px lines. The largest cell
stands for the screen: the overlay is drawn there at 1:1 by the same renderer as
over the game, so the preview cannot drift from the result, and eight markers
place it. Beside it is the list of metrics; below are appearance and the FPS
limits.

- There is no Save button. Each change replaces `config.toml` atomically and
  `Ctrl+Z` undoes it. The running overlay compares the file's content, so no
  write is missed.
- Changing what a built-in preset shows produces `Custom`; the preset itself
  stays as it was.
- A config file that cannot be read is kept as `config.toml.bak` before it is
  replaced. A running overlay keeps the last good settings.
- "Pick window" starts `kmit run`; "Stop" is what `kmit stop` does. A cancelled
  picker changes nothing.
- The window is plain GTK 4 without libadwaita, so it looks the same on every
  desktop. It is dark only.

### From the list to the lines of the overlay

The list is read from top to bottom, skipping what is off. Neighbours of the same
group share a line; anything else starts a new one.

| Group | Line |
|---|---|
| FPS, frametime | FPS at the left, the last value at the right edge |
| frametime graph | alone |
| GPU load, temperature, power | `GPU` and its values in columns |
| CPU load, temperature | `CPU` and its values in columns |
| VRAM | alone |
| RAM | alone |
| average FPS | alone |
| 1% low | alone |

So moving GPU temperature below CPU load gives it a second `GPU` line under the
CPU. Values fill the columns from the left in list order. Numbers are right
aligned in a space wide enough for the usual maximum, so they do not move as
they change; an FPS of 1000 or more widens a small overlay.

- The list's "Memory" is VRAM and RAM. A config that shows only one of them
  keeps only that one until the entry is switched off and on.
- Entries that are off keep their place. The list's order is stored as `order`;
  what is shown stays in `rows`.
- Rows of a 0.1.0 config are read as a sequence and grouped by the same rule.

### Bar

The same groups in the same order, side by side and divided by 1 px lines, with
the graph short and inline. The Bar preset shows what Full does; a custom layout
is a bar when the Layout control says so. Each number has the space of its
widest usual value (four digits for FPS), so nothing moves. A bar wider than the
monitor less the margins continues on a further row, broken between groups: all
values stay readable at their size.

### Look

Window `#0A0A0A`, segmented controls `#000000`, lines `#232323`, text `#EDEDED`,
`#A1A1A1` and `#7D7D7D`. White is the only accent, for focus and the on state;
colour is left to the FPS limits. Geist for text, Geist Mono for numbers. No
gradients, glows or shadows. Below 822 px of width the cells stack.

GTK CSS has no grid, container queries or line height, so layout is done with
boxes and size groups, the width is watched in code, and the dotted stage, the
FPS scale and the colour swatches are drawn with cairo.

The runs and the shortcuts are a third row, below the controls that change the
overlay.

## Source layout

| Path | Contents |
|---|---|
| `src/capture.rs`, `src/dmabuf.rs` | portal, PipeWire format negotiation |
| `src/focused.rs` | the focused window through Mutter |
| `src/stats.rs` | FPS, frametime, 1% low |
| `src/sensors/` | NVIDIA, AMD, Intel, CPU and memory; a missing value is hidden |
| `src/render.rs` | draws the overlay |
| `src/overlay/` | the two display backends |
| `src/config.rs` | the config file and presets |
| `src/settings/` | the settings window: stage, metric list, FPS limits |
| `src/tray.rs`, `src/ipc.rs` | tray icon; the socket behind the commands |
| `src/state.rs`, `src/notify.rs` | baseline and runs; the notification |

## Not included

FPS limiting, registering system shortcuts, CSV logging, per-game CPU use (no process ID from the portal) and
CPU power (needs root).
