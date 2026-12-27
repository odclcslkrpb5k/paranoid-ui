//! Scrolling in fractions of a step. A device with scroll valuators (`XInput` 2.1) reports how far
//! its wheel or the fingers on a touchpad have gone since some start, and the server adds a button press
//! for each whole step for programs that know no better.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use paranoid_ui_base::{Event, Modifiers, Point};
use x11rb::protocol::xinput::{DeviceClass, DeviceClassData, Fp3232, ScrollType, XIDeviceInfo};

/// Steps are counted in 120ths, as `Event::Wheel` does.
const PARTS: f64 = 120.0;

/// More than this many steps between two events is no turn of a wheel but a new start.
const MAX_STEPS: f64 = 100.0;

/// Scrolling after this many milliseconds of none is a new gesture.
const PAUSE: u32 = 150;

/// This much the other way, in 120ths, and the user means it.
const TURN: u32 = 120;

/// Fingers that move down a touchpad drift sideways too. One way leads, and what goes the other is
/// dropped until it outweighs the lead.
#[derive(Clone, Copy, Debug)]
struct Gesture {
    device: u16,
    lead: Way,
    /// How far it went that way.
    led: u32,
    /// How much further it has since gone the other way than this one.
    rival: u32,
    /// When it last scrolled, by the server's clock.
    time: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Way {
    Vertical,
    Horizontal,
}

impl Way {
    pub(crate) const fn event(self, at: Point, by: i32, held: Modifiers) -> Event {
        match self {
            Self::Vertical => Event::Wheel(at, by, held),
            Self::Horizontal => Event::WheelAside(at, by, held),
        }
    }
}

#[derive(Debug)]
struct Axis {
    way: Way,
    /// How far the value goes in one step. Negative for a device that counts the other way.
    increment: f64,
    /// The value last seen, unless the pointer has been elsewhere since.
    last: Option<f64>,
    /// What was less than a 120th.
    rest: f64,
}

/// The scroll valuators of every device, by the device and the number of the valuator.
#[derive(Debug, Default)]
pub(crate) struct Wheels {
    axes: BTreeMap<(u16, u16), Axis>,
    touchpads: BTreeSet<u16>,
    gesture: Option<Gesture>,
}

impl Wheels {
    pub(crate) fn new(devices: &[XIDeviceInfo]) -> Self {
        let mut wheels = Self::default();
        for device in devices {
            wheels.learn(device.deviceid, &device.classes);
        }
        wheels
    }

    /// Takes note of what a device has now.
    pub(crate) fn learn(&mut self, device: u16, classes: &[DeviceClass]) {
        self.axes.retain(|(known, _), _| *known != device);
        for class in classes {
            let DeviceClassData::Scroll(scroll) = &class.data else {
                continue;
            };
            let way = if scroll.scroll_type == ScrollType::HORIZONTAL {
                Way::Horizontal
            } else {
                Way::Vertical
            };
            let increment = real(scroll.increment);
            if increment.abs() > f64::EPSILON {
                let axis = Axis { way, increment, last: None, rest: 0.0 };
                self.axes.insert((device, scroll.number), axis);
            }
        }
    }

    /// Notes whether a device is a touchpad. A wheel may report fractions of a step too, so that says nothing.
    pub(crate) fn note(&mut self, device: u16, is_touchpad: bool) {
        if is_touchpad {
            self.touchpads.insert(device);
        } else {
            self.touchpads.remove(&device);
        }
    }

    pub(crate) fn is_touchpad(&self, device: u16) -> bool {
        self.touchpads.contains(&device)
    }

    /// The pointer has been where nobody told of its scrolling.
    pub(crate) fn forget(&mut self) {
        self.gesture = None;
        for axis in self.axes.values_mut() {
            (axis.last, axis.rest) = (None, 0.0);
        }
    }

    /// Which way and how far a movement of the pointer scrolled, in 120ths of a step. `mask` says which
    /// valuators changed, a bit for each, and `values` has those in order.
    ///
    /// `None` when it did not scroll at all, and 0 for scrolling that is not meant.
    pub(crate) fn moved(
        &mut self,
        device: u16,
        mask: &[u32],
        values: &[Fp3232],
        time: u32,
    ) -> Option<(Way, i32)> {
        let mut moved = self.turned(device, mask, values);
        // Of one event, too, the larger part leads.
        moved.sort_by_key(|&(_, by)| Reverse(by.unsigned_abs()));
        let first = moved.first().map(|&(way, _)| (way, 0));
        let mut led = first?;
        for (way, by) in moved {
            if self.leads(device, way, by, time) && led.1 == 0 {
                led = (way, by);
            }
        }
        Some(led)
    }

    /// Whether this is the way the fingers mean to go.
    fn leads(&mut self, device: u16, way: Way, by: i32, time: u32) -> bool {
        let by = by.unsigned_abs();
        let new = Gesture { device, lead: way, led: by, rival: 0, time };
        let goes_on =
            |last: &Gesture| last.device == device && time.wrapping_sub(last.time) < PAUSE;
        let Some(mut gesture) = self.gesture.filter(goes_on) else {
            self.gesture = Some(new);
            return true;
        };
        gesture.time = time;
        if gesture.lead == way {
            gesture.led = gesture.led.saturating_add(by);
            gesture.rival = gesture.rival.saturating_sub(by);
        } else {
            gesture.rival = gesture.rival.saturating_add(by);
            if gesture.rival >= gesture.led.min(TURN) {
                gesture = Gesture { led: gesture.rival, ..new };
            }
        }
        self.gesture = Some(gesture);
        gesture.lead == way
    }

    /// How far each scroll valuator went.
    fn turned(&mut self, device: u16, mask: &[u32], values: &[Fp3232]) -> Vec<(Way, i32)> {
        let bits = mask.iter().flat_map(|word| (0..32).map(move |bit| word >> bit & 1 == 1));
        let numbers =
            (0..=u16::MAX).zip(bits).filter_map(|(number, is_set)| is_set.then_some(number));
        let mut moved = Vec::new();
        for (number, &value) in numbers.zip(values) {
            let Some(axis) = self.axes.get_mut(&(device, number)) else {
                continue;
            };
            let value = real(value);
            let Some(last) = axis.last.replace(value) else {
                continue;
            };
            let steps = (value - last) / axis.increment;
            if steps.abs() > MAX_STEPS {
                continue;
            }
            let parts = steps.mul_add(PARTS, axis.rest);
            let whole = parts.trunc();
            axis.rest = parts - whole;
            if whole != 0.0 {
                moved.push((axis.way, integer(whole)));
            }
        }
        moved
    }
}

fn real(value: Fp3232) -> f64 {
    f64::from(value.integral) + f64::from(value.frac) / 4_294_967_296.0
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "at most `MAX_STEPS` steps of 120; a cast would saturate anyway"
)]
fn integer(value: f64) -> i32 {
    value as i32
}

#[cfg(test)]
mod tests {
    use x11rb::protocol::xinput::{DeviceClassDataScroll, ScrollFlags};

    use super::*;

    fn fixed(value: f64) -> Fp3232 {
        let whole = value.floor();
        let mut frac = 0;
        let mut rest = value - whole;
        for bit in (0..32).rev() {
            rest *= 2.0;
            if rest >= 1.0 {
                rest -= 1.0;
                frac |= 1 << bit;
            }
        }
        Fp3232 { integral: integer(whole), frac }
    }

    /// Device 9 scrolls down on valuator 3 and right on 2, 15 to a step.
    fn wheels() -> Wheels {
        let class = |number, scroll_type, increment| DeviceClass {
            len: 6,
            sourceid: 9,
            data: DeviceClassData::Scroll(DeviceClassDataScroll {
                number,
                scroll_type,
                flags: ScrollFlags::default(),
                increment: fixed(increment),
            }),
        };
        let mut wheels = Wheels::default();
        let classes =
            [class(3, ScrollType::VERTICAL, 15.0), class(2, ScrollType::HORIZONTAL, -15.0)];
        wheels.learn(9, &classes);
        wheels
    }

    fn down(wheels: &mut Wheels, value: f64) -> Vec<(Way, i32)> {
        wheels.turned(9, &[0b1000], &[fixed(value)])
    }

    #[test]
    fn fractions_of_a_step_add_up_and_nothing_is_lost() {
        let mut wheels = wheels();
        assert_eq!(down(&mut wheels, 100.0), [], "the first value is only a start");
        assert_eq!(down(&mut wheels, 107.5), [(Way::Vertical, 60)]);
        assert_eq!(down(&mut wheels, 92.5), [(Way::Vertical, -120)]);
        let mut sum = 0;
        for step in 1..=300 {
            let moved = down(&mut wheels, 92.5 + f64::from(step) * 0.05);
            sum += moved.iter().map(|(_, by)| by).sum::<i32>();
        }
        assert!((119..=120).contains(&sum), "{sum}");
    }

    #[test]
    fn each_valuator_is_told_from_the_others_by_the_mask() {
        let mut wheels = wheels();
        // Valuators 0 and 1 are the pointer's place.
        let place = [fixed(5.0), fixed(6.0)];
        let all = |right, down| [place[0], place[1], fixed(right), fixed(down)];
        assert_eq!(wheels.turned(9, &[0b1111], &all(0.0, 0.0)), []);
        let moved = wheels.turned(9, &[0b1111], &all(15.0, 30.0));
        assert_eq!(moved, [(Way::Horizontal, -120), (Way::Vertical, 240)]);
        assert_eq!(wheels.turned(9, &[0b0011], &place), []);
        assert_eq!(wheels.turned(8, &[0b1000], &[fixed(9.0)]), [], "another device");
        assert_eq!(wheels.turned(9, &[0, 1], &[fixed(9.0)]), [], "valuator 32");
        assert_eq!(wheels.turned(9, &[!0], &[]), [], "a mask with no values");
    }

    #[test]
    fn what_was_scrolled_elsewhere_is_not_scrolled_here() {
        let mut wheels = wheels();
        down(&mut wheels, 0.0);
        wheels.forget();
        assert_eq!(down(&mut wheels, 150.0), []);
        assert_eq!(down(&mut wheels, 165.0), [(Way::Vertical, 120)]);
        assert_eq!(down(&mut wheels, 9e6), [], "a leap is a new start");
        assert_eq!(down(&mut wheels, 9e6 + 15.0), [(Way::Vertical, 120)]);
    }

    #[test]
    fn a_touchpad_is_one_until_it_is_said_to_be_none() {
        let mut wheels = wheels();
        assert!(!wheels.is_touchpad(9), "though it scrolls in fractions");
        wheels.note(9, true);
        assert!(wheels.is_touchpad(9) && !wheels.is_touchpad(8));
        // Another device has its number now.
        wheels.note(9, false);
        assert!(!wheels.is_touchpad(9));
    }

    #[test]
    fn a_device_that_never_scrolls_a_step_is_left_out() {
        let mut wheels = wheels();
        let scroll = DeviceClassDataScroll {
            number: 3,
            scroll_type: ScrollType::VERTICAL,
            flags: ScrollFlags::default(),
            increment: fixed(0.0),
        };
        let class = DeviceClass { len: 6, sourceid: 9, data: DeviceClassData::Scroll(scroll) };
        wheels.learn(9, &[class]);
        assert_eq!([down(&mut wheels, 0.0), down(&mut wheels, 50.0)].concat(), []);
    }

    /// What of a gesture gets through. Each event is a way, how far, and the milliseconds since the
    /// last.
    fn led(events: &[(Way, i32, u32)]) -> Vec<i32> {
        let mut wheels = Wheels::default();
        // The clock runs over within the gesture.
        let mut time = u32::MAX - 5;
        let through = events.iter().map(|&(way, by, after)| {
            time = time.wrapping_add(after);
            if wheels.leads(9, way, by, time) { by } else { 0 }
        });
        through.collect()
    }

    #[test]
    fn fingers_that_drift_sideways_do_not_scroll_back() {
        use Way::{Horizontal as H, Vertical as V};
        // Both recorded on a touchpad, by Quoin's session.
        assert_eq!(led(&[(V, 92, 0), (H, -14, 7), (V, 17, 7)]), [92, 0, 17]);
        let second = [(V, -155, 0), (H, 60, 7), (V, -148, 7), (V, -70, 7)];
        assert_eq!(led(&second), [-155, 0, -148, -70]);
        // Drift that comes first leads only until the fingers have really moved.
        assert_eq!(led(&[(H, 5, 0), (V, 40, 7), (H, 6, 7), (V, 40, 7)]), [5, 40, 0, 40]);
    }

    #[test]
    fn a_swipe_the_other_way_is_followed() {
        use Way::{Horizontal as H, Vertical as V};
        let turn = [(V, 500, 0), (H, 50, 7), (H, 50, 7), (H, 50, 7), (H, 50, 7), (V, 9, 7)];
        assert_eq!(led(&turn), [500, 0, 0, 50, 50, 0], "once it has gone a step");
        assert_eq!(led(&[(V, 500, 0), (H, 50, 150)]), [500, 50], "or after a pause");
        // A wheel that also tilts does so in whole steps, and none is lost.
        assert_eq!(led(&[(V, 120, 0), (H, 120, 9), (V, -120, 9)]), [120, 120, -120]);
    }

    #[test]
    fn of_one_event_the_larger_part_counts() {
        let mut wheels = wheels();
        let both = |right, down| [fixed(right), fixed(down)];
        assert_eq!(wheels.moved(9, &[0b1100], &both(0.0, 0.0), 0), None);
        assert_eq!(wheels.moved(9, &[0b1100], &both(-1.0, 15.0), 9), Some((Way::Vertical, 120)));
        assert_eq!(
            wheels.moved(9, &[0b0100], &[fixed(-2.0)], 18),
            Some((Way::Horizontal, 0)),
            "drift, and no move"
        );
    }
}
