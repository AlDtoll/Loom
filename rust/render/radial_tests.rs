use super::{Fixture, capture_fixture};
use loom_render::runtime::{Theme, packed};

type Stop = (f64, u32);

const BLUE: &[Stop] = &[(0., 0xffffffff), (1., 0x1060c0ff)];
const CENTER: [f64; 4] = [0.5, 0.5, 1., 1.];

fn check(
    stops: &[Stop],
    [w, h]: [u32; 2],
    [x, y, end_x, end_y]: [f64; 4],
    alpha: f64,
    limit: f64,
    rows: usize,
) {
    use std::fmt::Write;
    let (rx, ry) = (end_x - x, end_y - y);
    let mut source = format!(
        "quad 0 0 {} {} 0 808080ff 0 00000000\nopacity {alpha} 1\nradial 10 10 {w} {h} 0 {x} {y} {rx} {ry} 0",
        w + 20,
        h + 20
    );
    for (at, color) in stops {
        write!(source, " {at} {color:08x}").unwrap();
    }
    let image = capture_fixture(
        Fixture::read(&source),
        1.,
        [(w + 20) as f32, (h + 20) as f32],
    );
    assert_eq!(image.dimensions(), (w + 20, h + 20));
    let mut furthest = 0f64;
    let mut jump = 0f64;
    for row in (0..h).step_by(rows) {
        let mut previous = None::<([f64; 4], [f64; 4])>;
        for column in 0..w {
            let shown = image[(column + 10, row + 10)].0.map(f64::from);
            let dx = ((f64::from(column) + 0.5) / f64::from(w) - x) / rx;
            let dy = ((f64::from(row) + 0.5) / f64::from(h) - y) / ry;
            let at = dx.hypot(dy).min(1.);
            let i = stops
                .partition_point(|&(offset, _)| offset <= at)
                .saturating_sub(1)
                .min(stops.len() - 2);
            let (left, a) = stops[i];
            let (right, b) = stops[i + 1];
            let part = ((at - left) / (right - left)).clamp(0., 1.);
            let a = a.to_be_bytes().map(f64::from);
            let b = b.to_be_bytes().map(f64::from);
            let mixed = |i: usize| a[i] + (b[i] - a[i]) * part;
            let opacity = alpha * mixed(3) / 255.;
            let goal = std::array::from_fn(|i| mixed(i) * opacity + 128. * (1. - opacity));
            for k in 0..3 {
                furthest = furthest.max((shown[k] - goal[k]).abs());
                if let Some((found, expected)) = previous {
                    jump = jump.max((shown[k] - found[k]).abs() - (goal[k] - expected[k]).abs());
                }
            }
            previous = Some((shown, goal));
        }
    }
    assert!(furthest <= limit, "{source}, error {furthest}");
    assert!(jump <= limit, "{source}, jump {jump}");
}

#[test]
fn every_pixel_has_its_own_color() {
    for stops in [
        BLUE,
        &[(0.1, 0xff0000ff), (0.45, 0x00ff00ff), (0.9, 0x0000ffff)],
        &[(0., 0xffffffff), (0.72, 0xffffffff), (1., 0xffffff00)],
        &[(0., 0xffffffff), (1., 0)],
    ] {
        check(stops, [60, 60], CENTER, 1., 2., 1);
    }
    check(
        &[(0., 0xffb62766), (1., 0x0040ffff)],
        [60, 60],
        CENTER,
        0.5,
        2.5,
        1,
    );
    check(BLUE, [90, 40], CENTER, 1., 2., 1);
    check(BLUE, [80, 50], [0.3, 0.1, 0.8, 0.9], 1., 2., 1);
}

#[test]
fn a_large_gradient_is_as_smooth_as_a_small_one() {
    check(
        &[(0., 0xffffffff), (1., 0x000000ff)],
        [900, 640],
        CENTER,
        1.,
        2.5,
        7,
    );
    check(BLUE, [900, 640], [0.1, 0.2, 0.9, 1.], 1., 2.5, 7);
    check(
        &[(0., 0xffffffff), (0.78, 0xffffffff), (1., 0)],
        [900, 640],
        CENTER,
        1.,
        4.,
        7,
    );
}

#[test]
fn the_colors_of_a_theme_are_mixed_by_pixel_day_and_night() {
    for dark in [false, true] {
        let theme = Theme::standard(dark);
        let color = |name, opacity| packed(theme.token(name), opacity);
        check(
            &[(0., color("accent", 1.)), (1., color("background", 1.))],
            [60, 60],
            CENTER,
            1.,
            2.,
            1,
        );
        check(
            &[(0., color("text", 0.8)), (1., color("text", 0.))],
            [60, 60],
            CENTER,
            1.,
            2.,
            1,
        );
    }
}

#[test]
fn a_turned_circle_keeps_its_colors() {
    let picture = |transform: &str| {
        let source = format!(
            "quad 0 0 100 100 0 808080ff 0 00000000\n{transform}radial 20 20 60 60 0 0.5 0.5 0.5 0.5 0 0 ffffffff 1 1060c0ff"
        );
        capture_fixture(Fixture::read(&source), 1., [100., 100.])
    };
    let straight = picture("");
    let (s, c) = 30f64.to_radians().sin_cos();
    let turned = picture(&format!(
        "transform {c} {s} {} {c} {} {} 1\n",
        -s,
        50. - 50. * c + 50. * s,
        50. - 50. * s - 50. * c
    ));
    for y in 20..80 {
        for x in 20..80 {
            if (f64::from(x) - 49.5).hypot(f64::from(y) - 49.5) < 28. {
                for k in 0..3 {
                    assert!(
                        straight[(x, y)][k].abs_diff(turned[(x, y)][k]) <= 2,
                        "{x}, {y}"
                    );
                }
            }
        }
    }
}
