#![forbid(unsafe_code)]

use loom_scene_2d::{game::*, *};
use std::fmt::Write;
use std::io::{self, BufRead};

fn numbers<T: ToString, const N: usize>(a: Option<[T; N]>) -> String {
    a.map(|v| v.map(|x| x.to_string()).join(" "))
        .unwrap_or_else(|| "-".into())
}

fn answer(op: &str, a: &[i64]) -> String {
    let d = |i: usize| f64::from_bits(a[i] as u64);
    let f = |i: usize| f32::from_bits(a[i] as u32);
    match op {
        "r" if a.len() == 6 => numbers(
            unit_rect(
                Frame {
                    x: a[0],
                    y: a[1],
                    width: a[2],
                    height: a[3],
                },
                a[4],
                a[5],
            )
            .map(|v| v.map(f64::to_bits)),
        ),
        "l" if a.len() == 11 => {
            let m = Tilemap {
                width: a[0],
                height: a[1],
                tile_width: a[2],
                tile_height: a[3],
                ..Tilemap::default()
            };
            let Some(l) = Layout::new(&m, [d(4), d(5)], f(6)) else {
                return "?".into();
            };
            let p = [d(7), d(8)];
            format!(
                "{} {} {}",
                numbers(l.chunks([p[0], p[1], d(9), d(10)])),
                numbers(l.tile(p)),
                numbers(l.cell(p))
            )
        }
        "p" if a.len() == 34 => {
            let atlas = Pixels::new(
                [8, 4],
                (0..128).map(|i| a[0].wrapping_add(i * 37) as u8).collect(),
            );
            let part = Frame {
                x: a[1],
                y: a[2],
                width: a[3],
                height: a[4],
            };
            let size = [a[5], a[6]];
            let output = if a[7] < 0 {
                atlas.and_then(|p| p.scaled(part, size, a[7] == -1))
            } else {
                let tileset = Tileset {
                    tile_width: 4,
                    tile_height: 4,
                    columns: 2,
                    tile_count: 2,
                    ..Tileset::default()
                };
                let layers = (0..2)
                    .map(|i| TileLayer {
                        width: 4,
                        height: 3,
                        gids: a[10 + 12 * i..22 + 12 * i]
                            .iter()
                            .map(|&x| x as u32)
                            .collect(),
                        opacity: f(8 + i),
                        ..TileLayer::default()
                    })
                    .collect();
                let m = Tilemap {
                    width: 4,
                    height: 3,
                    tile_width: 4,
                    tile_height: 4,
                    tilesets: vec![tileset],
                    layers,
                    ..Tilemap::default()
                };
                Picture {
                    map: &m,
                    draw: None,
                    atlases: &[if a[7] == 0 { None } else { atlas }],
                }
                .pixels(0, part, size)
            };
            let Some(image) = output else {
                return "-".into();
            };
            let mut result = String::new();
            for byte in image.bytes() {
                let _ = write!(result, "{byte:02x}");
            }
            result
        }
        _ => "?".into(),
    }
}
fn main() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let mut fields = line.split_ascii_whitespace();
        if let Some(op) = fields.next() {
            println!(
                "{}",
                answer(
                    op,
                    &fields.filter_map(|s| s.parse().ok()).collect::<Vec<_>>()
                )
            );
        }
    }
}
