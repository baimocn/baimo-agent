"""Workspace 2 background layer. Never create an xdg-toplevel or forward input."""
import json
import os
import socket
import subprocess
import sys
import threading
import time

import cairo
import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Gtk4LayerShell", "1.0")
from gi.repository import Gtk4LayerShell as Layer, Gtk, Gdk, GLib

endpoint, wid, helper, checkpoint = sys.argv[1:]
Gtk.init()
if not Layer.is_supported():
    sys.exit("Wayland layer shell required")
loop = GLib.MainLoop()
window = Gtk.Window()
Layer.init_for_window(window)
Layer.set_namespace(window, "baimo-observer")
Layer.set_layer(window, Layer.Layer.BOTTOM)
Layer.set_keyboard_mode(window, Layer.KeyboardMode.NONE)
Layer.set_exclusive_zone(window, 0)
for edge in (Layer.Edge.LEFT, Layer.Edge.RIGHT, Layer.Edge.TOP, Layer.Edge.BOTTOM):
    Layer.set_anchor(window, edge, True)
    Layer.set_margin(window, edge, 24)
window.connect("realize", lambda w: w.get_surface().set_input_region(cairo.Region()))
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
top = Gtk.Label(label="白墨 AI 工作空间  ·  只读观察")
top.set_margin_top(10)
image = Gtk.Picture()
image.set_vexpand(True)
box.append(top)
box.append(image)
window.set_child(box)
visible = threading.Event()
busy = False
failures = 0
due = 0


def display(data, state):
    global busy, failures, due
    busy = False
    if not visible.is_set():
        return False
    try:
        texture = Gdk.Texture.new_from_bytes(GLib.Bytes.new(data))
        history = state["history"]
        step = history[-1].split()[0] if history else ""
        label = {"running": "运行中", "complete": "已完成", "paused": "已暂停",
                 "ready": "就绪"}.get(state["status"], "等待")
        top.set_text(f"白墨 AI  /  {wid}     ·     {label}   {len(history)} 步   {step}     ·     只读观察")
        image.set_paintable(texture)
        window.set_visible(True)
        failures = 0
    except (GLib.Error, KeyError, ValueError, IndexError):
        failures += 1
        if failures >= 3:
            loop.quit()
    due = time.monotonic() + (0.45 if state.get("status") == "running" else 3)
    return False


def frame():
    try:
        with socket.socket(socket.AF_UNIX) as conn:
            conn.settimeout(4)
            conn.connect(endpoint)
            conn.sendall(b"frame")
            with conn.makefile("rb") as stream:
                data = stream.read(5000000)
        with open(checkpoint) as f:
            state = json.load(f)
    except (ValueError, OSError):
        data, state = b"", {}
    GLib.idle_add(display, data, state)


def request():
    global busy
    if visible.is_set() and not busy and time.monotonic() >= due:
        busy = True
        threading.Thread(target=frame, daemon=True).start()
    return True


def changed(source, condition):
    global due
    if condition & (GLib.IO_HUP | GLib.IO_ERR):
        loop.quit()
        return False
    if os.read(source, 4096).splitlines()[-1:] == [b"2"]:
        due = 0
        visible.set()
        request()
    else:
        visible.clear()
        window.set_visible(False)
        image.set_paintable(None)
    print("observer", "visible" if visible.is_set() else "hidden", flush=True)
    return True


def alive():
    if not os.path.exists(endpoint):
        loop.quit()
        return False
    return True


with subprocess.Popen([helper, "--follow"], stdout=subprocess.PIPE) as child:
    GLib.io_add_watch(child.stdout.fileno(), GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR, changed)
    GLib.timeout_add(150, request)
    GLib.timeout_add_seconds(2, alive)
    try:
        loop.run()
    finally:
        child.terminate()
