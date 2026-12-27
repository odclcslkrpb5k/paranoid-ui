//! An icon in the tray of a small panel of our own, on a real X server: how it looks there, and what
//! happens when the panel comes and goes.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Button, Event, Image, Point, Size};
use paranoid_ui_x11::{Display, Incoming, TrayLook};
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::Event as X;
use x11rb::protocol::xproto::{
    AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent, ColormapAlloc,
    ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, ImageFormat,
    MOTION_NOTIFY_EVENT, PropMode, WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

struct Server(Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "a panic is the failure")]
fn start() -> Server {
    let mut process = Command::new("Xvfb")
        .args(["-displayfd", "1", "-screen", "0", "200x100x24", "-nolisten", "tcp"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("Xvfb is installed");
    let mut number = String::new();
    BufReader::new(process.stdout.take().unwrap()).read_line(&mut number).unwrap();
    Server(process, format!(":{}", number.trim()))
}

/// A panel with a tray, whose background is red.
struct Panel {
    x: RustConnection,
    root: u32,
    window: u32,
    depth: u8,
}

const RED: u32 = 0xffff_0000;

#[expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test helpers: a panic is the failure"
)]
impl Panel {
    /// With `clear`, it wants icons with opacity.
    fn new(server: &Server, clear: bool) -> Self {
        let start = Instant::now();
        // The server names its display a moment before it listens.
        let (x, _) = loop {
            match RustConnection::connect(Some(&server.1)) {
                Ok(connection) => break connection,
                Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
            }
            sleep(Duration::from_millis(5));
        };
        let screen = x.setup().roots.first().unwrap().clone();
        let deep = screen.allowed_depths.iter().find(|depth| depth.depth == 32).unwrap();
        let (depth, visual) = if clear {
            (32, deep.visuals.first().unwrap().visual_id)
        } else {
            (screen.root_depth, screen.root_visual)
        };
        let (window, colors) = (x.generate_id().unwrap(), x.generate_id().unwrap());
        x.create_colormap(ColormapAlloc::NONE, colors, screen.root, visual).unwrap();
        let look = CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(RED)
            .border_pixel(0)
            .colormap(colors)
            .event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        let class = WindowClass::INPUT_OUTPUT;
        x.create_window(depth, window, screen.root, 0, 0, 100, 40, 0, class, visual, &look)
            .unwrap()
            .check()
            .unwrap();
        x.map_window(window).unwrap();
        let panel = Self { x, root: screen.root, window, depth };
        if clear {
            let name = panel.atom("_NET_SYSTEM_TRAY_VISUAL");
            let (replace, kind) = (PropMode::REPLACE, AtomEnum::VISUALID);
            panel.x.change_property32(replace, window, name, kind, &[visual]).unwrap();
        }
        let selection = panel.atom("_NET_SYSTEM_TRAY_S0");
        panel.x.set_selection_owner(window, selection, 0_u32).unwrap();
        let news = [0, selection, window, 0, 0];
        let news = ClientMessageEvent::new(32, panel.root, panel.atom("MANAGER"), news);
        panel.x.send_event(false, panel.root, EventMask::STRUCTURE_NOTIFY, news).unwrap();
        panel.x.sync().unwrap();
        panel
    }

    fn atom(&self, name: &str) -> u32 {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// Waits for a window that asks for a place, and gives it one of this size.
    fn take(&self, ours: &mut Display, side: u32) -> u32 {
        let start = Instant::now();
        let window = loop {
            work(ours);
            if let Some(X::ClientMessage(e)) = self.x.poll_for_event().unwrap()
                && e.type_ == self.atom("_NET_SYSTEM_TRAY_OPCODE")
            {
                let [_, what, window, ..] = e.data.as_data32();
                assert_eq!(what, 0);
                break window;
            }
            assert!(start.elapsed() < PATIENCE, "no icon asked for a place");
            sleep(Duration::from_millis(1));
        };
        let info = self.atom("_XEMBED_INFO");
        let info = self.x.get_property(false, window, info, info, 0, 2).unwrap().reply().unwrap();
        assert_eq!(info.value32().unwrap().collect::<Vec<_>>(), [0, 1]);
        let hints = WmSizeHints::get_normal_hints(&self.x, window).unwrap().reply().unwrap();
        assert_eq!(hints.unwrap().min_size, Some((22, 22)), "Xfce hides it otherwise");
        self.x.reparent_window(window, self.window, 10, 5).unwrap().check().unwrap();
        self.resize(window, side);
        self.x.map_window(window).unwrap();
        self.x.sync().unwrap();
        self.settle(ours);
        window
    }

    fn resize(&self, window: u32, side: u32) {
        let change = ConfigureWindowAux::new().width(side).height(side);
        self.x.configure_window(window, &change).unwrap();
        self.x.sync().unwrap();
    }

    /// Says which colours its icons have, in so many bits a number.
    fn colours(&self, colours: &[u32], bits: u8) {
        let (name, window) = (self.atom("_NET_SYSTEM_TRAY_COLORS"), self.window);
        let (replace, kind) = (PropMode::REPLACE, AtomEnum::CARDINAL);
        if bits == 32 {
            self.x.change_property32(replace, window, name, kind, colours).unwrap();
        } else {
            let bytes: Vec<u8> = colours.iter().flat_map(|c| c.to_ne_bytes()).collect();
            self.x.change_property8(replace, window, name, kind, &bytes).unwrap();
        }
        self.x.sync().unwrap();
    }

    /// Lets the icon's program and the server do everything there is to do.
    fn settle(&self, ours: &mut Display) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..3 {
            self.x.sync().unwrap();
            events.extend(work(ours));
            // It waits for an answer, so the server has read what was sent before.
            ours.desktop().unwrap();
        }
        events
    }

    /// Blue, green and red of a pixel of the icon.
    fn pixel(&self, window: u32, x: i16, y: i16) -> [u8; 3] {
        let image = self.x.get_image(ImageFormat::Z_PIXMAP, window, x, y, 1, 1, !0);
        image.unwrap().reply().unwrap().data[..3].try_into().unwrap()
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.x.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
        self.x.sync().unwrap();
    }
}

/// Takes what has arrived for the icon.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn work(ours: &mut Display) -> Vec<Event> {
    let mut events = Vec::new();
    while let Some(incoming) = ours.next_incoming().unwrap() {
        if let Incoming::Window(id, event) = incoming {
            assert_eq!(ours.tray().map(|(id, _)| id), Some(id));
            events.push(event);
        }
    }
    events
}

/// Blue in the middle, clear in the left half of the rest, half clear in the right.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn look() -> TrayLook {
    let pixels = (0..400).map(|at| match (at % 20, at / 20) {
        (8..12, 8..12) => [0, 0, 255, 255],
        (0..10, _) => [0, 0, 0, 0],
        _ => [0, 0, 255, 128],
    });
    let icon = Image::new(Size::new(20, 20), pixels.collect()).unwrap();
    let icons = vec![Arc::new(icon)];
    TrayLook { title: "Icon".into(), class: "test".into(), icons, shapes: Vec::new() }
}

#[test]
fn the_icon_shows_the_panel_through_and_hears_the_mouse() {
    for clear in [false, true] {
        let server = start();
        let panel = Panel::new(&server, clear);
        let mut ours = Display::connect(Some(&server.1)).unwrap();
        ours.set_tray(Some(look())).unwrap();
        let icon = panel.take(&mut ours, 24);
        assert_eq!(ours.tray().unwrap().1, Size::new(24, 24));
        assert_eq!(panel.x.get_geometry(icon).unwrap().reply().unwrap().depth, panel.depth);
        // 2 pixels free on each side: it is not scaled up.
        let (middle, left) = (panel.pixel(icon, 12, 12), panel.pixel(icon, 4, 4));
        let (right, edge) = (panel.pixel(icon, 20, 4), panel.pixel(icon, 0, 0));
        assert_eq!(middle, [255, 0, 0]);
        if clear {
            // The colours are multiplied by the opacity, for a compositor to put together.
            assert_eq!((left, right, edge), ([0, 0, 0], [128, 0, 0], [0, 0, 0]));
        } else {
            assert_eq!((left, right, edge), ([0, 0, 255], [128, 0, 127], [0, 0, 255]));
        }
        // A smaller place has the whole of it, smaller.
        panel.resize(icon, 10);
        let events = panel.settle(&mut ours);
        assert!(events.contains(&Event::Resized(Size::new(10, 10))), "{events:?}");
        assert_eq!(panel.pixel(icon, 5, 5), [255, 0, 0]);
        panel.fake(MOTION_NOTIFY_EVENT, 0, 13, 9);
        panel.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        panel.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        let events = panel.settle(&mut ours);
        let at = Point::new(3, 4);
        let is_press = |e: &Event| matches!(e, Event::Pressed(p, Button::Left, ..) if *p == at);
        assert_eq!(events.iter().filter(|e| is_press(e)).count(), 1, "{events:?}");
        assert!(events.contains(&Event::Released(at, Button::Left)));
        ours.set_tray(None).unwrap();
        panel.settle(&mut ours);
        assert_eq!(ours.tray(), None);
        assert!(panel.x.get_geometry(icon).unwrap().reply().is_err(), "it is gone");
    }
}

#[test]
fn a_shape_has_the_colour_of_the_panel_and_changes_with_it() {
    /// The other three of the panel's colours, which are not used.
    const OTHERS: [u32; 9] = [0xffff; 9];
    let colours = |first: [u32; 3]| [&first[..], &OTHERS].concat();
    for clear in [false, true] {
        let server = start();
        let panel = Panel::new(&server, clear);
        panel.colours(&colours([0xffff, 0x8080, 0]), 32);
        let mut ours = Display::connect(Some(&server.1)).unwrap();
        // Green as it is drawn, which does not count.
        let shape = Image::new(Size::new(24, 24), vec![[0, 255, 0, 255]; 576]).unwrap();
        ours.set_tray(Some(TrayLook { shapes: vec![Arc::new(shape)], ..look() })).unwrap();
        let icon = panel.take(&mut ours, 24);
        assert_eq!(panel.pixel(icon, 12, 12), [0, 128, 255]);
        panel.colours(&colours([0, 0, 0]), 32);
        panel.settle(&mut ours);
        assert_eq!(panel.pixel(icon, 12, 12), [0, 0, 0], "another theme");
        // Whatever is no such list has it drawn as it is.
        for (list, bits) in [
            (colours([0x1_0000, 0, 0]), 32),
            (vec![0; 11], 32),
            (vec![0; 13], 32),
            (vec![], 32),
            (vec![0; 12], 8),
        ] {
            panel.colours(&colours([0, 0, 0]), 32);
            panel.settle(&mut ours);
            assert_eq!(panel.pixel(icon, 12, 12), [0, 0, 0]);
            panel.colours(&list, bits);
            panel.settle(&mut ours);
            assert_eq!(panel.pixel(icon, 12, 12), [255, 0, 0], "{list:?}");
        }
        panel.colours(&colours([0, 0, 0]), 32);
        let name = panel.atom("_NET_SYSTEM_TRAY_COLORS");
        panel.x.delete_property(panel.window, name).unwrap();
        panel.settle(&mut ours);
        assert_eq!(panel.pixel(icon, 12, 12), [255, 0, 0], "it names none any more");
    }
}

/// Its window has opacity, and it does not say that icons may have it: what is behind cannot show through.
#[test]
fn in_a_panel_of_another_depth_nothing_is_drawn_over_what_was_there() {
    let server = start();
    let panel = Panel::new(&server, true);
    let name = panel.atom("_NET_SYSTEM_TRAY_VISUAL");
    panel.x.delete_property(panel.window, name).unwrap().check().unwrap();
    let mut ours = Display::connect(Some(&server.1)).unwrap();
    ours.set_tray(Some(look())).unwrap();
    let icon = panel.take(&mut ours, 24);
    let depth = |window| panel.x.get_geometry(window).unwrap().reply().unwrap().depth;
    assert_ne!(depth(icon), depth(panel.window));
    let seen = || {
        let format = ImageFormat::Z_PIXMAP;
        panel.x.get_image(format, icon, 0, 0, 24, 24, !0).unwrap().reply().unwrap().data
    };
    let first = seen();
    assert_ne!(panel.pixel(icon, 20, 4), panel.pixel(icon, 4, 4), "half clear, and clear");
    panel.x.clear_area(true, icon, 0, 0, 0, 0).unwrap();
    panel.settle(&mut ours);
    assert!(seen() == first, "drawn again");
    ours.set_tray(Some(look())).unwrap();
    panel.settle(&mut ours);
    assert!(seen() == first, "set again");
    let clear = Image::new(Size::new(24, 24), vec![[0; 4]; 576]).unwrap();
    ours.set_tray(Some(TrayLook { icons: vec![Arc::new(clear)], ..look() })).unwrap();
    panel.settle(&mut ours);
    assert_eq!(
        panel.pixel(icon, 12, 12),
        panel.pixel(icon, 0, 0),
        "nothing of the old one is left"
    );
}

#[test]
fn it_waits_for_a_panel_and_outlives_it() {
    let server = start();
    // Before any panel. A connection of the test's own keeps the server from starting over.
    let first = Panel::new(&server, false);
    let selection = first.atom("_NET_SYSTEM_TRAY_S0");
    first.x.set_selection_owner(0_u32, selection, 0_u32).unwrap();
    first.x.sync().unwrap();
    let mut ours = Display::connect(Some(&server.1)).unwrap();
    ours.set_tray(Some(look())).unwrap();
    work(&mut ours);
    assert_eq!(ours.tray(), None);
    for _ in 0..2 {
        let panel = Panel::new(&server, false);
        let icon = panel.take(&mut ours, 24);
        assert_eq!(panel.pixel(icon, 12, 12), [255, 0, 0]);
        // It ends without a word, and its windows with it.
        drop(panel);
        let start = Instant::now();
        while ours.tray().is_some() {
            work(&mut ours);
            assert!(start.elapsed() < PATIENCE, "it never noticed");
            sleep(Duration::from_millis(1));
        }
    }
    // A panel may also give the icon back to the screen before it goes.
    let panel = Panel::new(&server, false);
    let icon = panel.take(&mut ours, 24);
    panel.x.reparent_window(icon, panel.root, 0, 0).unwrap().check().unwrap();
    panel.settle(&mut ours);
    assert_eq!(ours.tray(), None);
    assert!(panel.x.get_geometry(icon).unwrap().reply().is_err(), "it does not stay on the screen");
}
