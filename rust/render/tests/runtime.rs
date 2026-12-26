#![forbid(unsafe_code)]
use loom_render::{Frame, list::Error, runtime::*};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::Trust,
    session::Session,
};

struct Lines;
impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.encode_utf16().count() as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 16.,
            height: 16.,
        }
    }
}

#[test]
fn layout_display_is_borrowed_with_its_absolute_clips() {
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let mut session =
        Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut display = Display::default();
    let viewport = Size {
        width: 400.,
        height: 700.,
    };
    page.show(&mut session, &mut Lines, viewport).unwrap();
    page.display(viewport, Grid::default(), &mut display);
    let input = Input::from(&display);
    input.validate().unwrap();
    let Input::Runtime(frame) = input else {
        panic!()
    };
    assert!(std::ptr::eq(frame.display, &display));
    assert!(display.ops.iter().any(|op| matches!(op, Op::Text { .. })));
    let full = display.ops.len();
    page.display(
        Size {
            height: 1.,
            ..viewport
        },
        Grid::default(),
        &mut display,
    );
    Input::from(&display).validate().unwrap();
    assert!(display.ops.len() < full);
    assert!(display.layers.iter().all(|l| l.clip.height <= 1.));
}

#[test]
fn malformed_runtime_tables_are_refused_before_indexing() {
    let mut display = Display::default();
    let frame = Frame {
        width: 10.,
        height: 20.,
        ..Default::default()
    };
    let layer = DisplayLayer {
        element: 1,
        instance: 2,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    };
    let op = Op::Fill {
        frame,
        color: [1., 0., 0.5, 0.5],
        radius: 0.,
        ellipse: true,
    };
    display.ops.push(op);
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers.push(layer);
    display.layers.push(DisplayLayer {
        ops: u32::MAX,
        ..layer
    });
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers[1].ops = 1;
    display.layers.push(layer);
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers.pop();
    display.layers[0].opacity = f64::NAN;
    assert_eq!(Input::from(&display).validate(), Err(Error::Geometry));
    let rect = rectangle(op, 0.5).unwrap();
    assert_eq!(rect.shape.radii, [5.; 4]);
    assert_eq!(rect.color, 0xff008040);
}

#[test]
fn layer_pose_rotates_then_scales_about_the_absolute_center() {
    let frame = Frame {
        x: 5.,
        y: 6.,
        width: 20.,
        height: 12.,
    };
    assert_eq!(
        transform(frame, Pose::default()).unwrap(),
        loom_render::geometry::Affine::IDENTITY
    );
    let pose = Pose {
        offset: [4., -1.],
        scale: [2., 0.25, 1.5],
        rotation: 90.,
    };
    let t = transform(frame, pose).unwrap();
    assert_eq!(t.apply(15., 12.), (19., 11.));
    assert_eq!(t.apply(16., 12.), (19., 14.));
    assert_eq!(t.apply(15., 16.), (17., 11.));
    assert_eq!(
        transform(
            frame,
            Pose {
                rotation: f64::NAN,
                ..pose
            }
        ),
        Err(Error::Geometry)
    );
}

#[test]
fn solid_batches_validate_every_layer_and_operation() {
    let mut display = Display::default();
    let frame = Frame {
        width: 10.,
        height: 12.,
        ..Default::default()
    };
    let layer = DisplayLayer {
        element: 1,
        instance: 2,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    };
    let fill = |color| Op::Fill {
        frame,
        color,
        radius: 0.,
        ellipse: false,
    };
    display
        .layers
        .extend([layer, DisplayLayer { ops: 16, ..layer }]);
    display.ops.resize(32, fill([1.; 4]));
    let solid = |d: &Display| Input::from(d).validated_solid_clip();
    assert_eq!(solid(&display), Ok(Some(frame)));
    display.layers[1].clip.x = 1.;
    assert_eq!(solid(&display), Ok(None));
    display.layers[1].clip.x = 0.;
    display.layers[0].opacity = 0.4;
    assert_eq!(solid(&display), Ok(None));
    display.layers[0].opacity = 1.;
    display.ops[31] = fill([1., 1., 1., 0.75]);
    assert_eq!(solid(&display), Ok(None));
    display.ops[31] = fill([1., f64::NAN, 1., 1.]);
    assert_eq!(solid(&display), Err(Error::Geometry));
    display.layers[1].ops = 40;
    assert_eq!(solid(&display), Err(Error::Index));
}
