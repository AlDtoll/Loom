#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    model::SlotId,
    session::{Event, Input, Session},
};
use loom_scene_3d::{DocumentScene, NoPhysics, Rest, Trust};

#[test]
fn compiled_scene_retains_handles_moves_one_mesh_and_hides_its_group() {
    let libs = Libraries::standard();
    let opts = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libs,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let document = loom_compiler::compile(include_str!("fixtures/room.loom"), &opts)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let mut session = Session::open(
        decode(&document, DecodeProfile::Bundled).unwrap(),
        loom_runtime::model::Trust::App,
    )
    .unwrap();
    let root = session
        .instances()
        .iter()
        .position(|e| e.kind == 24)
        .unwrap();
    let mut scene = DocumentScene::new(Trust::App);
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.snapshot.added.len(), 3);
    assert_eq!(frame.picture.instances.len(), 2);
    assert_eq!(frame.picture.view.eye, [0., 5., 5.]);
    assert_eq!(frame.picture.view.background, 0xff563412);
    assert!(frame.light.projection.is_none());
    let cube = frame.snapshot.added[1];
    assert_eq!(frame.snapshot.get(cube).unwrap().world[3], [1., 2., 0., 1.]);
    assert_eq!(frame.picture.instances[0].color, 0xff0000ff);
    session
        .step(&[Event::Set(SlotId(0), Input::Int(5))])
        .unwrap();
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert_eq!(frame.snapshot.get(cube).unwrap().world[3], [5., 2., 0., 1.]);
    assert!(frame.snapshot.added.is_empty());
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(frame.snapshot.changed.is_empty());
    session
        .step(&[Event::Set(SlotId(1), Input::Bool(false))])
        .unwrap();
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(frame.picture.instances.is_empty());
    assert!(frame.snapshot.get(cube).unwrap().bounds.is_none());
}
