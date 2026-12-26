#![forbid(unsafe_code)]
use loom_scene_3d::*;
#[test]
fn cancellation_and_underflow() {
    for scale in [1f32, 1e-20, 1e20] {
        let m = Submesh::new(
            vec![[0.; 3], [scale, 0., 0.], [0., scale, 0.]],
            vec![],
            vec![0, 1, 2],
            Trust::App,
        )
        .unwrap();
        assert_eq!(m.normals, [[0., 0., 1.]; 3]);
        let m = Submesh::new(m.positions, vec![], vec![0, 1, 2, 0, 2, 1], Trust::App).unwrap();
        assert_eq!(m.normals, [[0., 1., 0.]; 3])
    }
}
#[test]
fn damaged_and_over_budget() {
    assert!(Submesh::new(vec![[0.; 3]; 25001], vec![], vec![], Trust::Untrusted).is_err());
    assert!(Submesh::new(vec![[0.; 3]], vec![], vec![0; 35001 * 3], Trust::Untrusted).is_err());
    for bad in [vec![1], vec![0, 0, u32::MAX], vec![0, 1, 2]] {
        assert!(Submesh::new(vec![[0.; 3]], vec![], bad, Trust::App).is_err())
    }
    for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(Submesh::new(vec![[x; 3]], vec![], vec![], Trust::User).is_err())
    }
}

#[test]
fn generated_and_model_meshes_keep_their_render_attributes() {
    use loom_terrain_particles::{Mesh, primitives::Primitive};
    let mut mesh = Mesh::default();
    Primitive::Box.build(&mut mesh).unwrap();
    let original = mesh.clone();
    let mesh = generated_mesh(mesh, Trust::App).unwrap();
    assert_eq!(mesh.indices(), original.indices);
    for (v, other) in mesh.vertices().iter().zip(original.vertices) {
        assert_eq!(v.position, other.position);
        assert_eq!(v.color, other.color);
        assert_eq!(
            loom_terrain_particles::Vertex::pack_normal(v.normal),
            other.normal
        );
    }
    let mut sub = Submesh::new(
        vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]],
        vec![],
        vec![0, 1, 2],
        Trust::App,
    )
    .unwrap();
    sub.colors = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    sub.uv = vec![[0., 0.], [1., 0.], [0., 1.]];
    let mesh = sub.into_raster_mesh(Trust::App).unwrap();
    assert_eq!(mesh.indices(), [0, 1, 2]);
    let v = mesh.vertices()[2];
    assert_eq!(v.color.to_le_bytes(), [9, 10, 11, 12]);
    assert_eq!(v.uv, [0., 1.]);
    assert_eq!(v.normal, [0., 0., 1.]);
}

#[test]
fn arriving_model_replaces_all_submeshes_in_one_snapshot() {
    let mut words = vec![0x334d4754, 1, 1, 0, 2];
    words.extend([
        1f32.to_bits(),
        0,
        0,
        1f32.to_bits(),
        0,
        0.5f32.to_bits(),
        u32::MAX,
        1,
        1,
    ]);
    for x in [0f32, 4.] {
        words.extend([3, 1, 0, 0]);
        words.extend([x, 0., 0., x + 1., 0., 0., x, 1., 0.].map(f32::to_bits));
        words.extend([0, 1, 2]);
    }
    let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let model = loom_model_payload::decode(&bytes, Trust::App.payload_limits()).unwrap();
    let asset = ModelAsset::prepare(&model, Trust::App).unwrap();
    let mut d = Driver::new(Trust::App);
    let id = Id {
        index: 0,
        generation: 1,
    };
    let f = d.frame(
        0.,
        [60.; 2],
        &[
            Command::Add(None, Node::default()),
            Command::Model(id, Some(7)),
        ],
        &mut NoPhysics,
        &mut Rest,
    );
    assert!(f.picture.instances.is_empty());
    d.model_asset(7, Some(asset)).unwrap();
    let f = d.frame(0., [60.; 2], &[], &mut NoPhysics, &mut Rest);
    assert_eq!(f.picture.instances.len(), 2);
    assert_eq!(f.snapshot.get(id).unwrap().bounds.unwrap().hi, [5., 1., 0.]);
    assert_eq!(f.picture.instances[0].mesh.indices(), [0, 1, 2]);
    assert_eq!(
        f.picture.instances[1].mesh.vertices()[0].position,
        [4., 0., 0.]
    );
    assert!(
        f.picture
            .instances
            .iter()
            .all(|i| i.color == 0xff0000ff && !i.surface.culls && i.surface.flips_back)
    );
    d.model_asset(7, None).unwrap();
    let f = d.frame(0., [60.; 2], &[], &mut NoPhysics, &mut Rest);
    assert!(f.picture.instances.is_empty());
    assert!(f.snapshot.get(id).unwrap().bounds.is_none());
}
