use super::{Point, widgets::Kind};

pub const HAND: &str = "pointingHand";
pub const BEAM: &str = "iBeam";
pub const UNTRUSTED_MAX_FPS: f64 = 30.;

pub fn over_text<'a>(
    concealed: bool,
    action: impl FnOnce() -> Option<&'a str>,
    link: impl FnOnce() -> bool,
    field: bool,
    selectable: impl FnOnce() -> bool,
) -> Option<&'a str> {
    if concealed {
        return Some(HAND);
    }
    if let Some(shape) = action() {
        return Some(shape);
    }
    if link() {
        return Some(HAND);
    }
    (field || selectable()).then_some(BEAM)
}

#[derive(Default, Clone, Copy)]
pub struct Shape<'a> {
    pub kind: Kind,
    pub cursor: &'a str,
    pub interactive: bool,
    pub disabled: bool,
    pub tap: bool,
    pub role: &'a str,
}
impl<'a> Shape<'a> {
    pub fn belongs(self, buttons: bool) -> bool {
        !self.cursor.is_empty()
            || self.kind == Kind::StepSlider && self.interactive
            || buttons
                && !self.disabled
                && (self.kind == Kind::Button || self.tap)
                && self.role != "none"
    }
    pub fn name(self, over_step: impl FnOnce() -> bool) -> Option<&'a str> {
        if !self.cursor.is_empty() {
            return Some(self.cursor);
        }
        (self.kind != Kind::StepSlider || over_step()).then_some(HAND)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct State {
    pub point: Point,
    pub hover: f64,
    pub roll: f64,
    pub pitch: f64,
    pub yaw: f64,
}
impl State {
    pub fn weighted(point: Point, hover: f64, roll: f64, pitch: f64, yaw: f64) -> Self {
        Self {
            point: Point {
                x: point.x * hover,
                y: point.y * hover,
            },
            hover,
            roll,
            pitch,
            yaw,
        }
    }
    pub fn transformed(point: Point, hover: f64, roll: f64, pitch: f64, yaw: f64) -> Self {
        Self::weighted(
            point,
            hover,
            roll,
            -pitch * point.y * hover,
            yaw * point.x * hover + if yaw != 0. { roll } else { 0. },
        )
    }
}

pub fn clear_background(had_colors: bool, has_colors: bool) -> bool {
    had_colors && !has_colors
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down,
    Drag,
    Up,
    OtherDrag,
    OtherUp,
    Moved,
    Exited,
    Other,
}

#[derive(Default)]
pub struct Capture {
    pressed: Option<(u32, u32)>,
}
impl Capture {
    pub fn forget(&mut self, window: u32, view: u32) {
        if self.pressed == Some((window, view)) {
            self.pressed = None
        }
    }
    pub fn receiver(
        &mut self,
        window: u32,
        event: Event,
        hit: impl FnOnce() -> Option<u32>,
    ) -> Option<u32> {
        let held = self.pressed.filter(|p| p.0 == window).map(|p| p.1);
        if event == Event::Up {
            self.pressed = None
        }
        if event == Event::Drag || event == Event::Up && held.is_some() {
            return held;
        }
        let target = hit();
        if event == Event::Down {
            self.pressed = target.map(|id| (window, id))
        }
        target
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct View {
    pub id: u32,
    pub window: u32,
    pub during_drag: bool,
    pub inside: bool,
    pub hit: bool,
}
pub fn track(
    window: u32,
    event: Event,
    reports_moves: bool,
    views: &mut [View],
    mut send: impl FnMut(u32, bool),
) {
    let held = match event {
        Event::Moved | Event::Exited | Event::Up | Event::OtherUp => false,
        Event::Drag | Event::OtherDrag => true,
        _ => return,
    };
    for entering in [false, true] {
        for v in views.iter_mut() {
            if v.window != window || held && !v.during_drag {
                continue;
            }
            let inside = event != Event::Exited && v.hit;
            if inside == entering
                && (inside != v.inside || inside && reports_moves && event == Event::Moved)
            {
                v.inside = inside;
                send(v.id, inside)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::pointer::{HoverCandidate, HoverTargets};
    use super::*;
    #[test]
    fn each_question_is_answered_by_first_enabled_except_chart() {
        let mut h = HoverTargets::new(63);
        h.take(HoverCandidate {
            instance: 1,
            action: true,
            color: true,
            chart: true,
            disabled: true,
            ..Default::default()
        });
        h.take(HoverCandidate {
            instance: 2,
            color: true,
            ..Default::default()
        });
        h.take(HoverCandidate {
            instance: 3,
            color: true,
            action: true,
            chart: true,
            ..Default::default()
        });
        assert_eq!(
            h.targets.map(|o| o.map(|c| c.instance)),
            [Some(3), Some(2), None, None, None, Some(1)]
        );
        assert!(!h.complete());
        for i in 0..6 {
            let mut h = HoverTargets::new(1 << i);
            h.take(HoverCandidate {
                instance: 7,
                busy: true,
                color: true,
                action: true,
                scrub: true,
                content: true,
                segments: true,
                chart: true,
                ..Default::default()
            });
            assert!(h.complete());
            assert!(h.targets[i].is_some());
            assert_eq!(h.targets.iter().flatten().count(), 1);
            h.drop_busy();
            assert!(h.targets.iter().all(Option::is_none));
        }
    }
    #[test]
    fn text_priority_short_circuits() {
        assert_eq!(
            over_text(true, || panic!(), || panic!(), true, || true),
            Some(HAND)
        );
        assert_eq!(
            over_text(false, || Some("crosshair"), || panic!(), true, || true),
            Some("crosshair")
        );
        assert_eq!(
            over_text(false, || None, || true, true, || true),
            Some(HAND)
        );
        for (field, select) in [(true, false), (false, true), (false, false)] {
            assert_eq!(
                over_text(false, || None, || false, field, || select),
                (field || select).then_some(BEAM)
            )
        }
    }
    #[test]
    fn shape_step_and_buttons() {
        let default = Shape::default();
        let views = [
            Shape {
                cursor: "crosshair",
                disabled: true,
                ..default
            },
            Shape {
                kind: Kind::StepSlider,
                interactive: true,
                ..default
            },
            Shape {
                kind: Kind::StepSlider,
                disabled: true,
                ..default
            },
            Shape {
                kind: Kind::Button,
                ..default
            },
            Shape {
                tap: true,
                ..default
            },
            Shape {
                tap: true,
                role: "none",
                ..default
            },
            Shape {
                kind: Kind::Button,
                disabled: true,
                ..default
            },
            default,
        ];
        let names = |buttons, step| {
            views
                .iter()
                .filter(|v| v.belongs(buttons))
                .map(|v| v.name(|| step))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(false, true), [Some("crosshair"), Some(HAND)]);
        assert_eq!(
            names(true, false),
            [Some("crosshair"), None, Some(HAND), Some(HAND)]
        );
    }
    #[test]
    fn weighted_state_and_angles() {
        let s = State::weighted(Point { x: 0.5, y: -0.25 }, 0.4, 1., 2., 3.);
        assert_eq!(
            [s.point.x, s.point.y, s.hover, s.roll, s.pitch, s.yaw],
            [0.2, -0.1, 0.4, 1., 2., 3.]
        );
        let s = State::transformed(
            Point { x: 0.5, y: -0.5 },
            0.5,
            0.1,
            6f64.to_radians(),
            12f64.to_radians(),
        );
        assert_eq!(
            [s.point.x, s.point.y, s.hover, s.roll],
            [0.25, -0.25, 0.5, 0.1]
        );
        assert!((s.pitch - 1.5f64.to_radians()).abs() < 1e-12);
        assert!((s.yaw - 3f64.to_radians() - 0.1).abs() < 1e-12);
        assert_eq!(UNTRUSTED_MAX_FPS, 30.);
        assert!(clear_background(true, false));
        assert!(!clear_background(true, true))
    }
    #[test]
    fn pressed_view_only_gets_drags_in_its_window() {
        let mut c = Capture::default();
        assert_eq!(c.receiver(1, Event::Down, || Some(5)), Some(5));
        assert_eq!(c.receiver(2, Event::Drag, || panic!()), None);
        assert_eq!(c.receiver(1, Event::Up, || panic!()), Some(5));
        assert_eq!(c.receiver(1, Event::Up, || Some(6)), Some(6));
    }
    #[test]
    fn exits_before_entry_and_only_repeats_moves_on_request() {
        let mut views = [
            View {
                id: 1,
                hit: true,
                ..View::default()
            },
            View {
                id: 2,
                inside: true,
                ..View::default()
            },
        ];
        let mut log = Vec::new();
        for reports in [false, false, true] {
            track(0, Event::Moved, reports, &mut views, |i, b| {
                log.push((i, b))
            })
        }
        assert_eq!(log, [(2, false), (1, true), (1, true)]);
    }
}
