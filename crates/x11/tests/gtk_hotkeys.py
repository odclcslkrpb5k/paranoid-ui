"""Says for each keysym on the command line how GTK 3 writes it with Ctrl and Alt, and which key and
modifiers it reads out of what we wrote."""

import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

HELD = Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.MOD1_MASK

for line in sys.stdin:
    symbol, ours = line.split()
    symbol = int(symbol, 16)
    read = Gtk.accelerator_parse(ours)
    is_read = (read.accelerator_key, read.accelerator_mods) == (symbol, HELD)
    print(ours, Gtk.accelerator_name(symbol, HELD), is_read)
