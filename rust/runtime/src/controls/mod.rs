#![forbid(unsafe_code)]

pub mod gesture;
pub mod hit;
pub mod pointer;
pub mod wheel;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub mod widgets;

fn swift_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
fn swift_max(a: f64, b: f64) -> f64 {
    if b >= a { b } else { a }
}

pub mod batch;
pub mod characters;
pub mod clipboard;
pub mod field;
pub mod input_keys;
pub mod keyboard;
pub mod menu;
pub mod menu_events;
pub mod pickers;
pub mod scroll;
pub mod step_slider;
pub mod submenu;
pub mod swipe_wheel;
pub mod tabs;
