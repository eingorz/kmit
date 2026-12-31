<h1><img src="docs/banner.png" alt="Kmit: FPS overlay for any window on Linux" width="100%"></h1>

[![CI](https://github.com/eingorz/kmit/actions/workflows/ci.yml/badge.svg)](https://github.com/eingorz/kmit/actions/workflows/ci.yml)

Kmit shows the FPS of any window as an overlay on Linux: run it, pick the window,
and nothing is loaded into the game.

*The overlay in the banner uses the Full preset. Its FPS, frametime and graph are
sample data from the built-in synthetic frame source; the GPU, CPU and memory
readings are real.*

![The settings window](docs/settings.png)

*`kmit settings`. No measurement is running, so FPS, frametime and graph are
sample data; the other readings are real. Taken on a virtual X server, hence the
monitor's name. The run history and the shortcuts are below.*

## Install and run

Needs GTK 4.12 or newer, PipeWire, a ScreenCast portal, and Rust 1.88 or newer.
On Arch: `pacman -S --needed base-devel rust clang pkgconf git gtk4 libpipewire libglvnd`,
plus `xorg-xwayland` and your desktop's `xdg-desktop-portal` backend.

```sh
git clone https://github.com/eingorz/kmit
cd kmit
cargo build --release
./target/release/kmit            # pick a window
./target/release/kmit settings   # change what is shown and how
./target/release/kmit stop       # close the overlay
```

To install it with a menu entry on Arch, run `makepkg -si` in `packaging/`.

In the settings, "Pick window" starts measuring and turns into "Stop". The list
on the right switches metrics on and off; its order is the order on the overlay.

Settings are stored in `~/.config/kmit/config.toml`. A running overlay follows
changes to the file at once.

## Shortcuts and comparing

Add these as custom shortcuts in your system's keyboard settings. The settings
window shows them with the path to copy; Kmit does not register them itself.

| Command | |
|---|---|
| `kmit toggle` | measure the focused window, then hide or show the overlay |
| `kmit compare` | keep the average FPS as the baseline |
| `kmit compare clear` | forget the baseline |

On GNOME, `kmit toggle` measures the window you are in, with no dialog. Elsewhere,
when that fails, or with "Ask every time" chosen in the settings, the system's
picker opens. Plain `kmit` and "Pick window" always open it.

With a baseline the overlay shows the average of the last 30 seconds of drawing
and the change, such as `117 +17 %`. Run `kmit compare` again to replace the
baseline. It survives restarts and shows its age once it is from an earlier run.
After changing a graphics setting, play for 30 seconds before reading the number.

![A bar with a comparison against a baseline](docs/bar.png)

*The Bar preset with a baseline three days old, on a virtual X server. FPS comes
from the synthetic frame source; GPU, CPU and memory are real.*

When a measurement of 30 seconds or more ends, a notification gives the average,
the length and the share of time under your warning limit. The last 20 runs are
listed in the settings.

## How it works

Kmit normally asks the desktop for the window through the ScreenCast portal, the path
screen sharing uses, and receives it as a PipeWire stream. The compositor sends
a frame whenever the window redraws. Kmit counts the frames' timestamps and never
reads the picture.

Mutter caps window streams at 60 FPS by default, which would be wrong for
anything faster. Negotiating `maxFramerate` as `0/1` removes the cap; a control
run with `60/1` while the window drew 180 FPS measured 59.97.

The overlay is a layer-shell surface where the compositor offers one, and an
XWayland override-redirect window on GNOME. Its input region is empty, so clicks
pass through. More in [docs/design.md](docs/design.md).

## Compared with MangoHud

GNOME, RTX 5070 Ti, `vkcube` at 2560×1440 on a 180 Hz monitor:

| Frame limit | MangoHud FPS | Kmit FPS | Difference | MangoHud 1% low | Kmit 1% low |
|---|---|---|---|---|---|
| 60 | 60.28 | 59.93 | -0.58 % | 59.8 | 40.2 |
| 120 | 120.24 | 118.97 | -1.06 % | 117.6 | 48.1 |
| 180 | 180.07 | 179.08 | -0.55 % | 178.5 | 82.2 |
| none | 2617.52 | 1309.49 | -49.97 % | 492.3 | 451.3 |

`scripts/compare_mangohud.py` repeats the measurement. It needs `mangohud`,
`vkcube` and one click in the window picker.

With 0.1.0, the Full preset and the synthetic source, the overlay used 0.47 % of one CPU
core and 60 MB of resident memory (28 MB private). That excludes capturing a
window.

## Limits

- The number is **displayed** FPS, not rendered FPS. Far above the monitor's
  refresh rate Kmit counts fewer frames than the game renders.
- **1% low is approximate.** Timestamps are taken when the compositor records a
  frame, so its jitter is included, as the table shows. No preset includes it.
  The graph has the same jitter.
- **CPU and GPU readings are for the whole system.** The portal does not say
  which process owns the window.
- The overlay is placed on a monitor, not attached to the window.
- The system asks which window to measure on every start, except for
  `kmit toggle` on GNOME.
- No FPS limiter and no frame logging. MangoHud remains the tool for benchmarks.

## Support

| | Tested | Not tested |
|---|---|---|
| Desktop | GNOME (Wayland): capture and overlay | KDE, Hyprland, niri, Sway; X11 and gamescope sessions are not supported |
| Applications | `vkcube`, a fullscreen test window; a real game by eye, without measuring | Proton as such, FPS accuracy in real games |
| GPU | NVIDIA; AMD sensor files on an integrated GPU | AMD graphics cards, Intel |
| Settings window | mouse and keyboard on a virtual X server | screen readers, more than one monitor, fractional scaling |
| Tray icon | 0.2.0 menu against a test tray host | the new menu entries, KDE and other real trays; GNOME shows none without an extension |
| Shortcut on the focused window | a headless GNOME compositor (Mutter 51) | a real desktop session and a bound key |
| Toggle, compare, summary, bar | synthetic frames on a virtual X server | a real window, a system shortcut on a desktop, layer-shell, a visible notification |

## Licence

Kmit is MIT licensed, see [LICENSE](LICENSE). It bundles these fonts under the
SIL Open Font License 1.1:

- Geist and Geist Mono, [assets/fonts/OFL-Geist.txt](assets/fonts/OFL-Geist.txt)
- Inter, [assets/fonts/OFL-Inter.txt](assets/fonts/OFL-Inter.txt)
- IBM Plex Sans Condensed, [assets/fonts/OFL-IBMPlex.txt](assets/fonts/OFL-IBMPlex.txt)

Inter and IBM Plex stay so that overlays configured with 0.1.0 look as chosen.
