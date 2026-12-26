#![forbid(unsafe_code)]

use loom_render::{
    Frame,
    border::{Border, BorderDrawing, fitted_corners},
    list::{BoxShape, Error},
    stroke::StrokeOutlines,
};

#[test]
fn inset_limits_and_proportional_corners() {
    let frame = Frame {
        width: 80.,
        height: 50.,
        ..Default::default()
    };
    let corners = [80., 20., -5., 20.];
    assert_eq!(
        fitted_corners(frame, corners, 5., false),
        [25., 15., 0., 15.]
    );
    let [tl, tr, br, bl] = fitted_corners(frame, corners, 5., true);
    assert!((tl + bl - 50.).abs() < 0.00001);
    assert!((tl - 5. * tr).abs() < 0.00001);
    assert_eq!(br, 0.);
}

#[test]
fn line_is_inset_by_the_model_width_and_stroked_at_the_current_width() {
    let shape = BoxShape {
        frame: Frame {
            width: 100.,
            height: 40.,
            ..Default::default()
        },
        radii: [10., 0., 6., 0.],
        smooth: false,
    };
    let mut drawing = BorderDrawing::default();
    let mut cache = StrokeOutlines::default();
    drawing
        .prepare(
            shape,
            u32::MAX,
            Border::Line {
                border: 4.,
                width: Some(8.),
                dash: &[12., 8.],
                phase: 0.,
                trim: None,
            },
            true,
            &mut cache,
        )
        .unwrap();
    let list = drawing.list();
    assert_eq!(list.layers.len(), 1);
    assert_eq!(list.verbs, [0, 1, 1, 3, 1, 1, 3, 4]);
    assert_eq!(
        list.coordinates,
        [
            10., 2., 98., 2., 98., 34., 98., 36.20914, 96.20914, 38., 94., 38., 2., 38., 2., 10.,
            2., 5.581722, 5.581722, 2., 10., 2.
        ]
    );
    assert_eq!(list.dashes, [12., 8.]);
    assert_eq!(
        drawing.prepare(
            shape,
            u32::MAX,
            Border::Line {
                border: 4.,
                width: None,
                dash: &[2.; 33],
                phase: 1.,
                trim: None
            },
            false,
            &mut cache
        ),
        Err(Error::Limit)
    );
    assert!(drawing.list().commands.is_empty());
}
