# 3D physics and soft bodies

`compare_3d.py` and `compare_deformables.py` compare this crate with the last Swift implementation, step by step and bit by bit. Both take that Swift code from git.

## Differences on the Mac

On Linux and Windows Swift used Loom's own SIMD types. This crate gives the same bits as that build: 1,170 steps of the 3D physics and 1,080 steps of the soft bodies, no difference. On the Mac Swift used Apple's `simd`, which rounds a few operations differently. Without `--portable-simd` the scripts therefore report differences on a Mac. This is expected. The two Swift builds differ from each other in the same numbers.

Measured on arm64 against Swift with Apple's `simd`, as the largest distance between the same body in both runs:

| Scene | Largest distance | Steps |
| --- | ---: | ---: |
| `mixed_boxes_spheres_capsules_hulls` | 1.85 | 120 |
| `heightfield_mixed` | 1.24 | 120 |
| `compounds_and_mesh` | 0.39 | 120 |
| `sensors_and_events` | 0.19, with 76 events instead of 74 | 120 |
| `ccd_sweep_and_kinematic` | 0.003 | 120 |
| `tower_sleep`, `pyramid`, `joints_all_types`, `queries` | below 0.00002 | 30 to 240 |
| Soft bodies, `particles` | 0.029 | 120 |
| Soft bodies, the other eight scenes | below 0.0003 | 120 |

A pile amplifies the last bit at its first collisions, so it comes to rest differently than it did in the Swift version on a Mac. All systems now give the same result.
