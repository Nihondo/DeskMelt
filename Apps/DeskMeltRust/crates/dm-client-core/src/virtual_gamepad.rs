//! The on-screen game pad (I-34 on the iPad, A-38 on Android): two groups of controls at the bottom corners, the D-pad with
//! View under the left thumb and A, B, X, Y with Menu under the right one, each with its shoulder button and trigger above,
//! and an analog stick on the inner side of each, in the lower row (G-85). This holds where each control is, which controls a
//! touch presses and how far a stick is pushed (`DMInput.VirtualGamepadLayout`); the app draws them and follows the touches
//! (`virtual_gamepad_touches`). The sizes come from `unit`, the side of the D-pad: a group is [`width`] wide and [`height`]
//! high, with its origin at the top left; all sizes are in the app's own units.

use dm_protocol::gamepad::buttons;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Left,
    Right,
}

/// What one element of a group stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// One button (`dm_protocol::gamepad::buttons`).
    Button(u32),
    LeftTrigger,
    RightTrigger,
    /// The whole D-pad: the direction depends on where it is touched (eight ways).
    Dpad,
    /// A stick: the finger that begins on it moves it until it lifts (`virtual_gamepad_touches`).
    LeftStick,
    RightStick,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// With all its edges (as Swift's `VirtualGamepadLayout.contains`).
    pub fn contains(&self, point: (f64, f64)) -> bool {
        point.0 >= self.x && point.0 <= self.x + self.width && point.1 >= self.y && point.1 <= self.y + self.height
    }

    pub fn mid(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub control: Control,
    pub frame: Rect,
    /// Drawn as a circle (face buttons, sticks), else a rounded rectangle.
    pub is_round: bool,
    /// The English label: most are names of buttons (A, LB, RT).
    pub label: &'static str,
}

/// What is pressed: buttons by `dm_protocol::gamepad::buttons` bits, the triggers (all the way or not at all) and the sticks
/// (-1…1 each axis, up and right positive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Press {
    pub buttons: u32,
    pub is_left_trigger: bool,
    pub is_right_trigger: bool,
    pub left_stick: (f64, f64),
    pub right_stick: (f64, f64),
}

impl Press {
    /// Everything either presses; each stick axis goes as far as the farther (`gamepad_merge`, the first winning a tie).
    pub fn merged(self, other: Self) -> Self {
        let farther = |a: f64, b: f64| if a.abs() >= b.abs() { a } else { b };
        Self {
            buttons: self.buttons | other.buttons,
            is_left_trigger: self.is_left_trigger || other.is_left_trigger,
            is_right_trigger: self.is_right_trigger || other.is_right_trigger,
            left_stick: (farther(self.left_stick.0, other.left_stick.0), farther(self.left_stick.1, other.left_stick.1)),
            right_stick: (farther(self.right_stick.0, other.right_stick.0), farther(self.right_stick.1, other.right_stick.1)),
        }
    }
}

// parity: P-virtual-gamepad
/// The row of the shoulder button and the trigger, and the space under it.
pub const SHOULDER_HEIGHT: f64 = 40.0;
pub const GAP: f64 = 10.0;
/// The side of a stick's square, as a share of `unit`.
pub const STICK_SCALE: f64 = 0.7;
/// Inside this share of a stick's radius the stick counts as centred; outside, the value starts from 0 at the edge.
pub const STICK_DEAD_ZONE: f64 = 0.15;

pub fn width(unit: f64) -> f64 {
    unit + GAP + unit * STICK_SCALE
}

pub fn height(unit: f64) -> f64 {
    unit + SHOULDER_HEIGHT + GAP
}

/// The square of the group's stick.
pub fn stick_frame(group: Group, unit: f64) -> Rect {
    let stick = unit * STICK_SCALE;
    let top = SHOULDER_HEIGHT + GAP;
    match group {
        Group::Left => Rect { x: unit + GAP, y: top + unit - stick, width: stick, height: stick },
        Group::Right => Rect { x: 0.0, y: top + unit - stick, width: stick, height: stick },
    }
}

/// The small L3 / R3 button (G-86): the size of View / Menu, in the middle of the room above the group's stick.
fn stick_button_frame(group: Group, unit: f64) -> Rect {
    let stick = stick_frame(group, unit);
    let small = unit * 0.2;
    let top = SHOULDER_HEIGHT + GAP;
    Rect { x: stick.x + (stick.width - small) / 2.0, y: top + (stick.y - top - small) / 2.0, width: small, height: small }
}

/// Whether `point` (in the group's coordinates) is on the group's stick, its edges included.
pub fn is_on_stick(point: (f64, f64), group: Group, unit: f64) -> bool {
    stick_frame(group, unit).contains(point)
}

/// The elements of a group, in drawing order.
pub fn elements(group: Group, unit: f64) -> Vec<Element> {
    let half = (unit - GAP) / 2.0;
    let top = SHOULDER_HEIGHT + GAP;
    let small = unit * 0.2;
    let rect = |x: f64, y: f64, width: f64, height: f64| Rect { x, y, width, height };
    match group {
        Group::Left => vec![
            Element { control: Control::LeftTrigger, frame: rect(0.0, 0.0, half, SHOULDER_HEIGHT), is_round: false, label: "LT" },
            Element { control: Control::Button(buttons::LEFT_SHOULDER), frame: rect(half + GAP, 0.0, half, SHOULDER_HEIGHT), is_round: false, label: "LB" },
            Element { control: Control::Dpad, frame: rect(0.0, top, unit, unit), is_round: true, label: "D-pad" },
            Element { control: Control::Button(buttons::BACK), frame: rect(unit - small, top, small, small), is_round: true, label: "View" },
            Element { control: Control::Button(buttons::LEFT_STICK), frame: stick_button_frame(Group::Left, unit), is_round: true, label: "L3" },
            Element { control: Control::LeftStick, frame: stick_frame(Group::Left, unit), is_round: true, label: "Left Stick" },
        ],
        Group::Right => {
            // The buttons keep their place on the screen: the group grows inward, to the left.
            let origin = unit * STICK_SCALE + GAP;
            let size = unit * 0.32;
            let face = |button: u32, label: &'static str, x: f64, y: f64| Element {
                control: Control::Button(button),
                frame: rect(origin + x * unit - size / 2.0, top + y * unit - size / 2.0, size, size),
                is_round: true,
                label,
            };
            vec![
                Element { control: Control::Button(buttons::RIGHT_SHOULDER), frame: rect(origin, 0.0, half, SHOULDER_HEIGHT), is_round: false, label: "RB" },
                Element { control: Control::RightTrigger, frame: rect(origin + half + GAP, 0.0, half, SHOULDER_HEIGHT), is_round: false, label: "RT" },
                Element { control: Control::Button(buttons::START), frame: rect(origin, top, small, small), is_round: true, label: "Menu" },
                face(buttons::Y, "Y", 0.5, 0.18),
                face(buttons::X, "X", 0.18, 0.5),
                face(buttons::B, "B", 0.82, 0.5),
                face(buttons::A, "A", 0.5, 0.82),
                Element { control: Control::Button(buttons::RIGHT_STICK), frame: stick_button_frame(Group::Right, unit), is_round: true, label: "R3" },
                Element { control: Control::RightStick, frame: stick_frame(Group::Right, unit), is_round: true, label: "Right Stick" },
            ]
        }
    }
}

/// What a finger at `point` (in the group's coordinates) presses of the buttons, the triggers and the D-pad: one control, or
/// two D-pad directions on a diagonal. Nothing outside the group, in the middle of the D-pad or on the stick (a stick follows
/// the finger that began on it: `virtual_gamepad_touches`).
pub fn press_at(point: (f64, f64), group: Group, unit: f64) -> Press {
    if unit <= 0.0
        || point.0 < 0.0
        || point.0 > width(unit)
        || point.1 < 0.0
        || point.1 > height(unit)
        || is_on_stick(point, group, unit)
    {
        return Press::default();
    }
    let all = elements(group, unit);
    // The shoulder row and View / Menu first: the small buttons sit in the corners of the D-pad's and the face buttons' squares.
    for element in &all {
        if is_small_control(element) && element.frame.contains(point) {
            return press_of(element.control, point, element.frame);
        }
    }
    match group {
        Group::Left => match all.iter().find(|element| element.control == Control::Dpad) {
            Some(dpad) if dpad.frame.contains(point) => press_of(Control::Dpad, point, dpad.frame),
            _ => Press::default(),
        },
        Group::Right => {
            // The nearest face button, within a reach a little larger than the button.
            let nearest = all.iter().filter(|element| is_face_button(element)).min_by(|a, b| distance(a.frame, point).total_cmp(&distance(b.frame, point)));
            match nearest {
                Some(face) if distance(face.frame, point) <= face.frame.width * 0.75 => press_of(face.control, point, face.frame),
                _ => Press::default(),
            }
        }
    }
}

/// How far a finger at `point` pushes the stick whose square is `frame`: the offset from the middle over the radius, up and
/// right positive, kept inside the circle (the finger may have slid off the stick), 0 inside the dead zone and from 0 at its
/// edge outside it.
pub fn stick_value(point: (f64, f64), frame: Rect) -> (f64, f64) {
    let radius = frame.width / 2.0;
    if radius <= 0.0 {
        return (0.0, 0.0);
    }
    let (mid_x, mid_y) = frame.mid();
    let (x, y) = ((point.0 - mid_x) / radius, (mid_y - point.1) / radius);
    let length = x.hypot(y);
    if length <= STICK_DEAD_ZONE {
        return (0.0, 0.0);
    }
    let scale = (length.min(1.0) - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE) / length;
    (x * scale, y * scale)
}

fn press_of(control: Control, point: (f64, f64), frame: Rect) -> Press {
    match control {
        Control::Button(button) => Press { buttons: button, ..Press::default() },
        Control::LeftTrigger => Press { is_left_trigger: true, ..Press::default() },
        Control::RightTrigger => Press { is_right_trigger: true, ..Press::default() },
        Control::LeftStick | Control::RightStick => Press::default(),
        Control::Dpad => {
            let (mid_x, mid_y) = frame.mid();
            let (dx, dy) = (point.0 - mid_x, point.1 - mid_y);
            // A dead zone in the middle, so that resting a thumb there presses nothing.
            if (dx * dx + dy * dy).sqrt() < frame.width * 0.12 {
                return Press::default();
            }
            // Eight ways: a direction is pressed within 67.5° of it (tan 22.5° ≈ 0.414).
            let mut pressed = 0;
            if -dy > dx.abs() * 0.414 {
                pressed |= buttons::DPAD_UP;
            }
            if dy > dx.abs() * 0.414 {
                pressed |= buttons::DPAD_DOWN;
            }
            if -dx > dy.abs() * 0.414 {
                pressed |= buttons::DPAD_LEFT;
            }
            if dx > dy.abs() * 0.414 {
                pressed |= buttons::DPAD_RIGHT;
            }
            Press { buttons: pressed, ..Press::default() }
        }
    }
}

/// The shoulder row, View / Menu and L3 / R3.
fn is_small_control(element: &Element) -> bool {
    !matches!(element.control, Control::Dpad | Control::LeftStick | Control::RightStick) && !is_face_button(element)
}

fn is_face_button(element: &Element) -> bool {
    matches!(element.control, Control::Button(button) if [buttons::A, buttons::B, buttons::X, buttons::Y].contains(&button))
}

fn distance(frame: Rect, point: (f64, f64)) -> f64 {
    let (mid_x, mid_y) = frame.mid();
    ((point.0 - mid_x).powi(2) + (point.1 - mid_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 160.0;

    fn at(group: Group, element: &Element) -> (f64, f64) {
        let _ = group;
        element.frame.mid()
    }

    #[test]
    fn a_group_is_as_high_as_its_width_and_the_shoulder_row() {
        assert_eq!(height(W), 160.0 + 40.0 + 10.0);
    }

    #[test]
    fn every_control_is_pressed_where_it_is_drawn() {
        for group in [Group::Left, Group::Right] {
            for element in elements(group, W) {
                let press = press_at(at(group, &element), group, W);
                match element.control {
                    Control::Button(button) => assert_eq!(press, Press { buttons: button, ..Press::default() }, "{}", element.label),
                    Control::LeftTrigger => assert!(press.is_left_trigger && press.buttons == 0),
                    Control::RightTrigger => assert!(press.is_right_trigger && press.buttons == 0),
                    // The middle of the D-pad is its dead zone; a stick is not a button.
                    Control::Dpad | Control::LeftStick | Control::RightStick => assert_eq!(press, Press::default()),
                }
            }
        }
    }

    #[test]
    fn the_dpad_has_eight_ways_and_a_dead_zone() {
        let top = SHOULDER_HEIGHT + GAP;
        let (mid_x, mid_y) = (W / 2.0, top + W / 2.0);
        let near = W * 0.4;
        let press = |dx: f64, dy: f64| press_at((mid_x + dx, mid_y + dy), Group::Left, W).buttons;
        assert_eq!(press(0.0, -near), buttons::DPAD_UP);
        assert_eq!(press(near, 0.0), buttons::DPAD_RIGHT);
        assert_eq!(press(near, near), buttons::DPAD_DOWN | buttons::DPAD_RIGHT);
        assert_eq!(press(-near, -near), buttons::DPAD_UP | buttons::DPAD_LEFT);
        assert_eq!(press(W * 0.05, W * 0.05), 0);
    }

    #[test]
    fn a_touch_between_face_buttons_presses_the_nearest_and_far_away_presses_nothing() {
        let top = SHOULDER_HEIGHT + GAP;
        let faces = W * STICK_SCALE + GAP;
        // A little right of the middle, nearer to B than to A.
        assert_eq!(press_at((faces + W * 0.65, top + W * 0.55), Group::Right, W).buttons, buttons::B);
        // The corner of the group, far from every button.
        assert_eq!(press_at((faces + W - 1.0, top + W - 1.0), Group::Right, W), Press::default());
        // Outside the group.
        assert_eq!(press_at((-5.0, 10.0), Group::Right, W), Press::default());
        assert_eq!(press_at((10.0, height(W) + 1.0), Group::Left, W), Press::default());
    }

    #[test]
    fn a_stick_is_pushed_from_its_middle_and_stays_in_the_circle() {
        let frame = Rect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        assert_eq!(stick_value((50.0, 50.0), frame), (0.0, 0.0));
        assert_eq!(stick_value((57.0, 50.0), frame), (0.0, 0.0), "inside the dead zone");
        let (x, y) = stick_value((50.0, 0.0), frame);
        assert!(x.abs() < 1e-9 && (y - 1.0).abs() < 1e-9, "up is positive");
        let (x, y) = stick_value((400.0, -250.0), frame);
        assert!((x.hypot(y) - 1.0).abs() < 1e-9, "off the stick, still inside the circle");
        let (x, y) = stick_frame(Group::Left, W).mid();
        assert_eq!(press_at((x, y), Group::Left, W), Press::default(), "a touch on the stick presses no button");
    }

    #[test]
    fn two_fingers_press_together() {
        let left = press_at((10.0, 10.0), Group::Left, W);
        let right = press_at((width(W) - 10.0, 10.0), Group::Right, W);
        assert!(left.is_left_trigger && right.is_right_trigger);
        assert!(left.merged(right).is_left_trigger && left.merged(right).is_right_trigger);
    }
}
