#!/usr/bin/env python3
"""Fullscreen native Wayland window for the M0 overlay check.

Prints one JSON line with the answer and the clicks that passed through the
red box (top-left corner, 40..400 x 40..160).
"""
import json
import math
import os

os.environ["GDK_BACKEND"] = "wayland"

import gi  # noqa: E402

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk  # noqa: E402

result = {"answer": "none", "clicks_through_box": 0, "was_fullscreen": False}


def activate(app):
    win = Gtk.ApplicationWindow(application=app, title="kmit M0 fullscreen")
    area = Gtk.DrawingArea(hexpand=True, vexpand=True)
    phase = [0.0]

    def draw(_area, cr, width, height):
        cr.set_source_rgb(0.05, 0.1, 0.2)
        cr.paint()
        cr.set_source_rgb(0.9, 0.9, 0.9)
        x = width / 2 + math.cos(phase[0]) * 200
        cr.arc(x, height * 0.75, 30, 0, 2 * math.pi)
        cr.fill()

    def tick(widget, _clock):
        phase[0] += 0.05
        widget.queue_draw()
        return True

    area.set_draw_func(draw)
    area.add_tick_callback(tick)

    text = Gtk.Label(
        label="1. Click inside the RED box (top left) three times.\n"
        "2. The window leaves fullscreen and returns once.\n"
        "3. Then answer: was the red box visible over this window the whole time?"
    )
    buttons = Gtk.Box(spacing=12, halign=Gtk.Align.CENTER)
    for label, answer in (("Yes, visible", "yes"), ("No, hidden", "no")):
        button = Gtk.Button(label=label)

        def done(_b, answer=answer):
            result["answer"] = answer
            app.quit()

        button.connect("clicked", done)
        buttons.append(button)

    panel = Gtk.Box(
        orientation=Gtk.Orientation.VERTICAL,
        spacing=16,
        halign=Gtk.Align.CENTER,
        valign=Gtk.Align.CENTER,
    )
    panel.append(text)
    panel.append(buttons)
    overlay = Gtk.Overlay()
    overlay.set_child(area)
    overlay.add_overlay(panel)
    win.set_child(overlay)

    click = Gtk.GestureClick()
    click.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)

    def pressed(_g, _n, x, y):
        if 40 <= x <= 400 and 40 <= y <= 160:
            result["clicks_through_box"] += 1

    click.connect("pressed", pressed)
    win.add_controller(click)

    def check_fullscreen():
        result["was_fullscreen"] |= win.is_fullscreen()
        return True

    GLib.timeout_add(500, check_fullscreen)
    GLib.timeout_add_seconds(12, lambda: win.unfullscreen())
    GLib.timeout_add_seconds(14, lambda: win.fullscreen())
    GLib.timeout_add_seconds(120, lambda: app.quit())
    win.fullscreen()
    win.present()


app = Gtk.Application(application_id="dev.kmit.M0")
app.connect("activate", activate)
app.run([])
print(json.dumps(result))
