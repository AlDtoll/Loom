#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_scene_3d::voxel_mesh;
use loom_terrain_particles::{Mesh, Vertex};
#[test]
fn testAQuadIsSplitAlongTheAskedDiagonal() {
    let v = std::array::from_fn(|i| Vertex::new([i as f32, 0., 0.], [0., 1., 0.], i as u32));
    let mut m = Mesh::default();
    for flip in [false, true] {
        m.quad_vertices(v, flip).unwrap()
    }
    assert_eq!(m.vertices, [v, v].concat());
    assert_eq!(m.indices, [0, 1, 2, 0, 2, 3, 5, 6, 7, 5, 7, 4])
}
#[test]
fn testBoundsCoverOnlyTheFilledCells() {
    let mut cells = [0; 120];
    for x in 2..=3 {
        for z in 0..2 {
            cells[24 + z * 6 + x] = 7
        }
    }
    let m = voxel_mesh([6, 5, 4], &cells, &[0; 64], 0.5, true);
    assert_eq!(m.triangles(), 12);
    assert_eq!(m.lo, [-0.5, 0.5, -1.]);
    assert_eq!(m.hi, [0.5, 1., 0.])
}
#[test]
fn testEmptyAndInvalidModelsHaveNoTriangles() {
    for (size, cells) in [
        ([3, 4, 5], vec![0; 60]),
        ([65, 1, 1], vec![1; 65]),
        ([usize::MAX; 3], vec![]),
        ([1; 3], vec![2]),
    ] {
        let m = voxel_mesh(size, &cells, &[0, 1], 1., true);
        assert!(m.vertices.is_empty() && m.indices.is_empty());
        assert_eq!([m.lo, m.hi], [[0.; 3]; 2])
    }
}
