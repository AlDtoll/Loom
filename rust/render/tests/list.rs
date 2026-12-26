#![forbid(unsafe_code)]

use loom_render::{TableRange, list::*};

#[test]
fn groups_cannot_take_commands_from_a_sibling() {
    let layers = [Layer::Opacity(0.5)];
    let group = |children| Command::Group { layer: 0, children };
    let list = DisplayList {
        layers: &layers,
        commands: &[group(1), group(1), group(0)],
        ..Default::default()
    };
    assert_eq!(list.validate(), Err(Error::Group));
    assert!(
        DisplayList {
            commands: &[group(2), group(1), group(0)],
            ..list
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn bad_brush_tables_and_unpresentable_dimensions_fail_before_drawing() {
    let quads = [Quad {
        gradient: Some(Gradient {
            angle: 90.,
            stops: TableRange {
                start: u32::MAX,
                count: 2,
            },
        }),
        ..Default::default()
    }];
    let list = DisplayList {
        commands: &[Command::Quad(0)],
        quads: &quads,
        ..Default::default()
    };
    assert_eq!(list.validate(), Err(Error::Index));
    let surface = Surface {
        width: 8192.,
        height: 8192.,
        scale: 1.,
        effects: true,
    };
    assert_eq!(surface.validate(), Err(Error::Surface));
    assert_eq!(
        Surface {
            width: f32::NAN,
            ..surface
        }
        .validate(),
        Err(Error::Surface)
    );
}

#[test]
fn nested_layers_obey_the_desktop_limit() {
    let layers = [Layer::Opacity(0.5)];
    for depth in [MAX_GROUP_DEPTH, MAX_GROUP_DEPTH + 1] {
        let commands: Vec<_> = (0..depth)
            .rev()
            .map(|count| Command::Group {
                layer: 0,
                children: count as u32,
            })
            .collect();
        let list = DisplayList {
            commands: &commands,
            layers: &layers,
            ..Default::default()
        };
        assert_eq!(list.validate().is_ok(), depth == MAX_GROUP_DEPTH);
    }
}

#[test]
fn path_ranges_must_cover_every_control_point_before_drawing() {
    let path = Path {
        verbs: TableRange { start: 0, count: 4 },
        coordinates: TableRange {
            start: 0,
            count: 12,
        },
        transform: loom_render::geometry::Affine::IDENTITY,
        style: PathStyle::Fill { even_odd: true },
        color: 0xffffffff,
        gradient: None,
    };
    let list = DisplayList {
        paths: &[path],
        verbs: &[0, 2, 3, 4],
        coordinates: &[0.; 12],
        commands: &[Command::Path(0)],
        ..Default::default()
    };
    assert_eq!(list.validate(), Ok(()));
    assert_eq!(
        DisplayList {
            verbs: &[0, 2, 4, 4],
            ..list
        }
        .validate(),
        Err(Error::Index)
    );
    assert_eq!(
        DisplayList {
            verbs: &[0, 2, 255, 4],
            ..list
        }
        .validate(),
        Err(Error::Geometry)
    );
    assert_eq!(
        DisplayList {
            coordinates: &[f32::NAN; 12],
            ..list
        }
        .validate(),
        Err(Error::Geometry)
    );
}
