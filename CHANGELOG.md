# Changelog

## 0.4.0

- On GNOME, `kmit toggle` with nothing running measures the focused window
  without asking. The picker still opens if that cannot be done, or if the
  settings window has the focus.
- A setting beside the shortcuts, "Focused window" (default) or "Ask every
  time". Choosing the second writes `toggle_window` to the config file, which
  0.3.0 cannot read.
- `kmit toggle --pick` always asks; the "Show or Hide Overlay" menu action uses
  it.

## 0.3.0

- `kmit toggle`, for a system shortcut: picks a window, and after that hides
  and shows the overlay. Measuring goes on while it is hidden.
- `kmit compare` keeps the average FPS as a baseline; the overlay then shows the
  current average and the change in percent. The baseline is kept until
  `kmit compare clear`.
- A notification when a measurement ends, and the last 20 runs in the settings.
- New Bar preset and layout: the overlay on one line.
- Settings show the commands to bind to shortcuts. The tray menu and the
  application's menu entry have the new commands.
- A gap between frames of a quarter of a second or more is no longer counted in
  any average.
- `SIGINT` and `SIGTERM` end a measurement properly.
- New icon, a K built from frametime bars, for the application and the tray.
- A config file that uses the Bar preset, a bar layout or has notifications
  switched off cannot be read by 0.2.0.

## 0.2.0

- New settings window: a neutral black surface, one list of metrics with live
  values, switches and reordering (drag, or Alt+Up and Down), placement by
  eight markers in the preview, and FPS limits dragged on a scale.
- "Pick window" in the settings starts measuring; it reads "Stop" while a
  measurement runs.
- New overlay: dim names, white values in aligned columns and a bar graph of
  frametimes. Geist Mono is the default font; Geist and Geist Mono are bundled.
- Overlay lines now follow the order of the list: neighbouring metrics of one
  group share a line. A custom layout from 0.1.0 keeps its metrics and order,
  but its lines are regrouped by this rule; for example, GPU and CPU load that
  shared a line are now on two, and VRAM and RAM have a line each.
- An existing config file keeps its font, colours, size and limits.
- The settings no longer edit the graph's history, height and range, or the
  two limit colours. Values in the config file are still used.
- A new `order` key in the config file, which 0.1.0 rejects.

## 0.1.0

First version.

- Measures the displayed FPS of a window picked in the system's screen-sharing
  dialog, without loading anything into the game.
- Click-through overlay: layer-shell where the compositor has it, XWayland on
  GNOME.
- Minimal, Compact, Full and Custom layouts; FPS, frametime, graph, 1% low
  (approximate), average FPS, GPU, CPU and memory readings.
- Settings window with a live preview. Changes apply to a running overlay.
- Tray icon where the desktop has a tray.
