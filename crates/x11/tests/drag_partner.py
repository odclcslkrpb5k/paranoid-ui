"""Another toolkit's window at the right of the screen, to drag from and to drop on.

`gtk3`, `gtk4` or `qt`, and what to answer to a drag: `ask` or `copy`. Says what happens to it, a line
each.
"""

import sys

URI = "file:///from-the-partner\r\n"
toolkit, answer = sys.argv[1:]


def say(*words):
    print(*words, flush=True)


def gtk3():
    import gi

    gi.require_version("Gdk", "3.0")
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gdk, Gtk

    every = Gdk.DragAction.COPY | Gdk.DragAction.MOVE | Gdk.DragAction.ASK
    chosen = Gdk.DragAction.ASK if answer == "ask" else Gdk.DragAction.COPY
    target = Gtk.TargetEntry.new("text/uri-list", 0, 0)
    window = Gtk.Window(type=Gtk.WindowType.POPUP)
    box = Gtk.EventBox()
    window.add(box)
    window.set_default_size(100, 100)
    window.move(200, 0)

    box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [target], every)
    box.connect("drag-data-get", lambda _w, _c, data, _i, _t: data.set_uris([URI.strip()]))
    box.connect("drag-data-delete", lambda *_: say("delete"))
    box.connect("drag-failed", lambda _w, _c, why: say("failed", why.value_nick) or True)
    box.connect("drag-end", lambda _w, c: say("end", c.get_selected_action().value_nicks))

    box.drag_dest_set(0, [target], every)

    def motion(_box, context, _x, _y, time):
        Gdk.drag_status(context, chosen, time)
        return True

    def drop(widget, context, _x, _y, time):
        widget.drag_get_data(context, Gdk.Atom.intern("text/uri-list", False), time)
        return True

    def received(_box, context, _x, _y, data, _info, time):
        say("got", repr(data.get_data()))
        Gtk.drag_finish(context, bool(data.get_data()), False, time)

    box.connect("drag-motion", motion)
    box.connect("drag-drop", drop)
    box.connect("drag-data-received", received)
    window.connect("map-event", lambda *_: say("ready"))
    window.show_all()
    Gtk.main()


def gtk4():
    import gi

    gi.require_version("Gdk", "4.0")
    gi.require_version("Gtk", "4.0")
    from gi.repository import Gdk, GLib, Gtk

    every = Gdk.DragAction.COPY | Gdk.DragAction.MOVE | Gdk.DragAction.ASK
    chosen = Gdk.DragAction.ASK if answer == "ask" else Gdk.DragAction.COPY
    Gtk.init()
    window = Gtk.Window(default_width=100, default_height=100, decorated=False)
    area = Gtk.Box()
    window.set_child(area)

    source = Gtk.DragSource(actions=every)
    content = Gdk.ContentProvider.new_for_bytes("text/uri-list", GLib.Bytes(URI.encode()))
    source.connect("prepare", lambda *_: content)
    source.connect("drag-cancel", lambda _s, _d, why: say("failed", why.value_nick) or False)
    source.connect("drag-end", lambda _s, _d, delete: say("end", "delete" if delete else "keep"))
    area.add_controller(source)

    taker = Gtk.DropTargetAsync.new(Gdk.ContentFormats.new(["text/uri-list"]), every)
    taker.connect("drag-enter", lambda *_: chosen)
    taker.connect("drag-motion", lambda *_: chosen)

    def dropped(_taker, drop, _x, _y):
        # Never waiting: the loop it would hold up is what brings the data.
        def read(stream, result):
            say("got", repr(stream.read_bytes_finish(result).get_data()))
            drop.finish(Gdk.DragAction.COPY)

        def opened(drop, result):
            stream, _kind = drop.read_finish(result)
            stream.read_bytes_async(9999, 0, None, read)

        drop.read_async(["text/uri-list"], 0, None, opened)
        return True

    taker.connect("drop", dropped)
    area.add_controller(taker)
    window.present()
    GLib.timeout_add(500, lambda: say("ready"))
    GLib.MainLoop().run()


def qt():
    from PyQt6.QtCore import QMimeData, Qt, QTimer, QUrl
    from PyQt6.QtGui import QDrag
    from PyQt6.QtWidgets import QApplication, QWidget

    action = Qt.DropAction
    every = action.CopyAction | action.MoveAction

    class Window(QWidget):
        def mouseMoveEvent(self, _event):
            drag, data = QDrag(self), QMimeData()
            data.setUrls([QUrl(URI.strip())])
            drag.setMimeData(data)
            say("end", drag.exec(every, action.CopyAction).name)

        def dragEnterEvent(self, event):
            event.setDropAction(action.CopyAction)
            event.accept()

        dragMoveEvent = dragEnterEvent

        def dropEvent(self, event):
            say("got", repr(bytes(event.mimeData().data("text/uri-list"))))
            event.setDropAction(action.CopyAction)
            event.accept()

    app = QApplication([])
    window = Window()
    window.setAcceptDrops(True)
    window.setWindowFlags(Qt.WindowType.X11BypassWindowManagerHint)
    window.setGeometry(200, 0, 100, 100)
    window.show()
    QTimer.singleShot(500, lambda: say("ready"))
    app.exec()


{"gtk3": gtk3, "gtk4": gtk4, "qt": qt}[toolkit]()
