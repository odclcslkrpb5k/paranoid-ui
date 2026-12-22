"""A GTK 3 program on the other side of the clipboard: `own BYTES`, or `read TIMES`."""

import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
mode, number = sys.argv[1], int(sys.argv[2])

if mode == "own":
    clipboard.set_text("".join(chr(97 + n % 26) for n in range(number)), -1)
    print("ready", flush=True)
    Gtk.main()
else:
    # Each request is made inside the answer to the one before.
    def answered(_clipboard, text):
        global number
        print(len(text) if text else "nothing", text[:3] if text else "", flush=True)
        number -= 1
        if number:
            clipboard.request_text(answered)
        else:
            Gtk.main_quit()

    clipboard.request_text(answered)
    Gtk.main()
