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
