# Kmit: an FPS overlay for any window

> Launch it, pick a window, see the FPS. No launch options, no game restart, nothing touches the game's process.

**Name:** *kmit* is Czech for a single oscillation, the root of *kmitočet* (frequency). Short, plain ASCII, easy to type in a terminal.

**Language:** the project is English only: UI, overlay, CLI output, desktop entry and documentation. There is no localization layer.

## Context

MangoHud has to be enabled in advance and is loaded into the game's process. For a quick "what FPS is this getting right now?" that is too much. The goal is a small Rust app that attaches to an already running game through the system window picker (the same one used for screen sharing) and shows a configurable overlay.

**"As universal as MangoHud" means:** it does not matter which desktop or GPU is used, or whether the game uses Vulkan, OpenGL, Proton or native Wayland.

## Done when

1. `kmit` opens the system window picker and shows an overlay with FPS within ±3 % of MangoHud at 60, 120 and 180 FPS.
2. The overlay is visible above a fullscreen game and lets clicks through.
3. Look and metrics can be changed in settings and the change shows immediately.

## M0 results (31 Dec 2026)

GNOME, RTX 5070 Ti, `vkcube` 2560×1440 on a 180 Hz monitor, `maxFramerate 0/1`, DMA-BUF, no lost buffers.

| limit | MangoHud FPS | kmit FPS | error | MangoHud 1% low | kmit 1% low |
|---|---|---|---|---|---|
| 60 | 60.28 | 59.93 | -0.58 % | 59.8 | 40.2 |
| 120 | 120.24 | 118.97 | -1.06 % | 117.6 | 48.1 |
| 180 | 180.07 | 179.08 | -0.55 % | 178.5 | 82.2 |
| uncapped | 2617.52 | 1309.49 | -49.97 % | 492.3 | 451.3 |

- A control run with `maxFramerate 60/1` at 180 FPS gave 59.97: the cap exists and `0/1` disables it.
- The overlay over a fullscreen Wayland window was visible and passed 3 of 3 clicks through.
- kmit used at most 0.2 % of one CPU core (measurement only, no overlay).

### Limits

- **kmit shows displayed FPS, not rendered FPS.** Above the monitor's refresh rate it counts fewer frames than MangoHud. No correction factor is applied.
- **1% low is only approximate.** A timestamp is taken when the compositor records the frame, not when the game submits it. At 120 FPS MangoHud sees a p99 of 8.4 ms, kmit 11.7 ms; compositor delays produce long/short interval pairs (for example 37 + 1 ms) and sometimes merge two frames. kmit never receives the game's commit time, so there is no honest fix. 1% low is therefore in no preset; it is an optional metric marked approximate.
- **The graph shows the gaps between frames as the compositor recorded them**, including its jitter, not the frametime inside the game.
- No real game has been tested yet.

## How FPS is measured

| Method | Touches the game | Verdict |
|---|---|---|
| Vulkan layer / `LD_PRELOAD` (MangoHud) | yes, needs a game restart | no |
| eBPF uprobes on driver functions | breakpoint in the game's code, needs root | no, anticheat risk |
| **ScreenCast portal + PipeWire** | **not at all** | **yes** |

The compositor sends a frame every time the window redraws. The picture is never read; only timestamps are counted. OBS uses the same path.

**Verified in the Mutter 51.2 sources:**
- A frame is produced when the window commits new content, not at the monitor's refresh rate.
- Window streams have a default cap of **60 FPS**. The range starts at `0/1`, and that value disables the limit, so it has to be negotiated. Without it the app would lie on a 180 Hz monitor.
- The cursor can cause false frames, hence cursor mode `Hidden`.

### Drawbacks of ScreenCast/PipeWire

| Drawback | Effect | Response |
|---|---|---|
| Only frames that reach the compositor are seen | without V-Sync a game may render 300 FPS and kmit shows less | label it "displayed FPS"; M0 measures the range |
| Frametime is the arrival time at the compositor, not time inside the game | graph and 1% low are less precise than MangoHud's | compared in M0 |
| Every frame is copied on the GPU | small performance cost, grows with resolution and FPS | DMA-BUF, measure it |
| Behaviour depends on the compositor | another desktop may have another FPS cap | test each desktop |
| The portal reveals neither PID nor window position | CPU/GPU are system wide, the overlay sticks to a monitor | accept |
| A window pick on every launch, the system shows a sharing icon | one extra click | accept, it is the wanted UX |

A window that redraws nothing shows `–`, not 0. That is enough for a quick FPS check; MangoHud remains better for precise benchmarks.

## UX

```
kmit  →  [system window picker]  →  overlay  →  ends when the window closes
```

- `kmit`: straight to the window picker. `kmit settings`: settings. `kmit stop`: quit. Both also get an application menu entry.
- A tray icon where the desktop supports it (on GNOME only with an extension).
- A cancelled pick exits quietly. Closing the game closes the overlay.

```
 Minimal      Compact                  Full
 ┌─────┐      ┌───────────────────┐    ┌──────────────────────┐
 │ 144 │      │ 144 FPS   6.9 ms  │    │ 144 FPS       6.9 ms │
 └─────┘      │ GPU 87%   CPU 34% │    │ ▁▂▁▁▃▁▁▂▁▁▇▁▁▂▁▁     │
              └───────────────────┘    │ GPU 87%  64°C  210 W │
                                       │ CPU 34%  58°C        │
                                       │ VRAM 7.2  RAM 14.1   │
                                       └──────────────────────┘
```

### Settings: dark bento, Linear style

The whole settings window is one screen of tiles, with no sidebar or pages. A tile's size matches its importance. The largest is the **real overlay at 1:1**, drawn by the same code as over the game, and it can be clicked directly.

```
┌ Kmit ────────────── Minimal  Compact  Full  Custom ──── ↶  ✕ ┐
│ ┌───────────────────────────────────────┐ ┌─────────────────┐ │
│ │                                       │ │ GPU             │ │
│ │     144 FPS            6.9 ms         │ │                 │ │
│ │     1% low 118                        │ │ Load         ●  │ │
│ │     ▁▂▁▁▃▁▁▂▁▁▇▁▁▂▁▁                  │ │ Temperature  ●  │ │
│ │   ┃ GPU  87%   64°C            ┃ ⠿    │ │ Power        ○  │ │
│ │     CPU  34%   58°C                   │ │ VRAM         ○  │ │
│ │                                       │ │                 │ │
│ │ dark  light  image                    │ │ Remove row      │ │
│ └───────────────────────────────────────┘ └─────────────────┘ │
│ ┌─────────────────┐ ┌───────────────────┐ ┌─────────────────┐ │
│ │ Position        │ │ Appearance        │ │ Add             │ │
│ │ ┌─────────┐┌──┐ │ │ Size           16 │ │ RAM             │ │
│ │ │▪        ││  │ │ │ Opacity      80 % │ │ Average FPS     │ │
│ │ └─────────┘└──┘ │ │ Corners      4 px │ │                 │ │
│ │ Margin    16 px │ │ Colours      ▪ ▪ ▪│ │ Interval 250 ms │ │
│ └─────────────────┘ └───────────────────┘ └─────────────────┘ │
└───────────────────────────────────────────────────────────────┘
```

| Tile | What it does |
|---|---|
| **Preview** | click selects a row; dragging `⠿` or `Alt+↑/↓` reorders |
| **Selected row** | only the options of the selection (FPS: thresholds and colours; graph: range and height; GPU: which card) |
| **Position** | map of the monitors in their real layout; click a corner or edge to move the overlay |
| **Appearance** | font, size, opacity, corners, overall colours |
| **Add** | unused metrics and the update interval |

With nothing selected the right tile shows the FPS thresholds. Changes apply at once, `Ctrl+Z` undoes them, there is no Save button. Changing a preset turns it into Custom and keeps the original. The preview uses live CPU and GPU values; FPS comes from a running measurement, otherwise from data labelled "sample".

#### Visual rules

| Element | Value |
|---|---|
| Background / tiles | `#0A0B0D` / `#111316` |
| Lines | 1 px `#22252A`, no shadows |
| Text / secondary text | `#E8E9EB` / `#8C9199` |
| Accent | `#8FB4D9`, only selection, focus and the on state |
| Corners | tiles 10 px, controls 6 px |
| Spacing | multiples of 4 px, 12 px between tiles |
| UI font | Inter 13 px, tile title 13 px medium |
| Overlay font | narrow, equal-width digits; candidate IBM Plex Sans Condensed |

- **Overlay:** almost black background, off-white text. Colour appears only when FPS drops below a threshold.
- **From Linear:** density, exact alignment, thin lines, keyboard control. Not the purple glow and gradients.
- **Bento in moderation:** every tile controls something. No decorative or marketing tiles, no card inside a card.
- **Banned:** gradients, glows, glass panels, emoji, an icon on every heading, slogans, a welcome screen.
- **Motion:** control state within 120 ms, row movement while dragging. Respects the system's reduced-motion setting.
- **Accessibility:** visible focus, text contrast at least 4.5:1, state never shown by colour alone.
- **Copy:** short names of things, in English.

Technically plain GTK4 (`relm4`) with custom CSS, without libadwaita, so the window looks the same on every desktop. V1 is dark only. In a narrow window the tiles stack, with the preview staying first.

The portal does not reveal the window's position, so the overlay sticks to a **monitor**, not a window. For fullscreen games there is no difference.

## Architecture

```
portal (ashpd) → PipeWire → FrameStats ┐
NVML / amdgpu / Intel, /proc, hwmon ───┼→ renderer → X11 | layer-shell
config.toml (watched for changes) ─────┘
```

| File | Role |
|---|---|
| `src/capture.rs` | portal, format negotiation, `SPA_META_Header` |
| `src/stats.rs` | FPS, frametime, 1% low; pure logic with tests |
| `src/sensors/{nvidia,amd,intel,cpu}.rs` | metrics; an unavailable one is hidden |
| `src/render.rs` | drawing the overlay (`tiny-skia`, `cosmic-text`) |
| `src/overlay/{x11,layer_shell}.rs` | display, one interface for both backends |
| `src/config.rs` | `~/.config/kmit/config.toml`, presets |
| `src/settings/{canvas,inspector,placement}.rs` | preview with row selection, options of the selection, monitor map |

- **Capture:** request DMA-BUF so the picture is not copied to RAM. Return buffers immediately. Discard the first, corrupted and empty frames.
- **Overlay:** desktops with layer-shell (KDE, Hyprland, niri, Sway) use the `overlay` layer. GNOME lacks it, so there an XWayland `override-redirect` window is used, which Mutter keeps in its own layer. An empty input region lets clicks through.
- **Redraw:** text 4 times a second, graph at most 10.

### Support

| Environment | v1 |
|---|---|
| GNOME (Wayland) | yes, tested |
| KDE, Hyprland, niri (Wayland) | v1 target, not yet tested in a live session |
| Sway and other wlroots | should work, untested |
| NVIDIA | yes, tested |
| AMD | sensor reading tested on an iGPU |
| Intel | from documentation only, untested |
| Pure X11 session, gamescope session | v2 |

## Milestones

- **M0, verification (decides the rest):** a CLI prints the FPS of the picked window. Compare with MangoHud on `vkcube` and one game at 60/120/180 FPS. Also verify the overlay over a fullscreen window. **If ±3 % is not met, work stops and the numbers and a proposal are reported.**
- **M1:** overlay on GNOME, Compact preset, NVIDIA and CPU sensors.
- **M2:** layer-shell, AMD and Intel, remaining presets, graph.
- **M3a:** settings window skeleton. A screenshot is sent and **the owner's approval is awaited** before the rest is built.
- **M3b:** complete settings, `.desktop` file, icon, README, PKGBUILD.

**Not in v1:** FPS limiting, CSV logging, per-game CPU use (the portal gives no PID), CPU power in watts (root only on this kernel).

## Risks

| Risk | Response |
|---|---|
| NVIDIA does not negotiate DMA-BUF | try more modifiers; shared memory only as a fallback with a warning |
| The overlay probably disables the game's direct scanout | measure the effect and state it in the README; likely true of any external overlay |
| A fullscreen game covers the XWayland overlay | M0 would reveal it; the fallback is a small GNOME Shell extension |

## Verification

- `cargo test`: statistics on synthetic time series (steady 60/180 FPS, stutters, a pause), config, missing sensors.
- `cargo clippy -- -D warnings` and a release build.
- Manual test on GNOME next to MangoHud: FPS table at 60/120/180, windowed and fullscreen, a Proton game and a native one.
- Settings by keyboard only, contrast, a narrow window; the preview must match the overlay over a game.
- Click through the overlay, window resize, game close, cancelled pick.
- Impact: game FPS with and without kmit, kmit's own CPU use (target under 1 % total).
- Running on KDE, Hyprland and niri. Needs a login into another session.
- Evidence: screenshots of the overlay and settings plus the measured table.
