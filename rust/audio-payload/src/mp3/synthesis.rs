use super::tables::HALF_WINDOW;
use std::{f64::consts::PI, sync::LazyLock};
fn cos(n: usize, d: usize) -> f32 {
    (n as f64 * PI / d as f64).cos() as f32
}
fn sin(n: usize, d: usize) -> f32 {
    (n as f64 * PI / d as f64).sin() as f32
}
const RT: f32 = 0.8660254;
fn dct6(x: [f32; 6]) -> [f32; 6] {
    let [x0, x1, x2, x3, x4, x5] = x;
    let c = cos(1, 8);
    let s = sin(1, 8);
    let c10 = x1 * c + x4 * s;
    let c11 = x1 * s - x4 * c;
    let a0 = x0 + x2;
    let a1 = x3 + x5;
    let c20 = a0 * c + a1 * s;
    let c21 = a0 * s - a1 * c;
    let b0 = x0 - x2;
    let b1 = x3 - x5;
    let s20 = b0 * s + b1 * c;
    let s21 = b0 * c - b1 * s;
    let p0a = c20 * cos(1, 12) + s20 * sin(1, 12);
    let p0b = s20 * cos(1, 12) - c20 * sin(1, 12);
    let d0 = p0a * 0.5 - c10;
    let e0 = p0b * RT;
    let p1a = (c21 + s21) * cos(1, 4);
    let p1b = (s21 - c21) * cos(1, 4);
    let d1 = p1a * 0.5 - c11;
    let e1 = p1b * RT;
    [c10 + p0a, c11 + p1a, d1 + e1, d0 + e0, d0 - e0, d1 - e1]
}
fn dct3(x: &[f32], out: &mut [f32]) {
    let n = x.len();
    let half = n / 2;
    if n == 4 {
        let u = x[0] + x[3];
        let t = x[1] + x[2];
        let v = x[0] - x[3];
        let w = x[1] - x[2];
        out.copy_from_slice(&[
            u + t,
            v * cos(1, 8) + w * sin(1, 8),
            (u - t) * cos(1, 4),
            v * sin(1, 8) - w * cos(1, 8),
        ]);
        return;
    }
    let mut a = [0.0; 8];
    let mut b = [0.0; 8];
    for i in 0..half {
        a[i] = x[i] + x[n - 1 - i];
        b[i] = x[i] - x[n - 1 - i];
    }
    let mut e = [0.0; 8];
    let mut o = [0.0; 8];
    dct3(&a[..half], &mut e[..half]);
    dct4(&b[..half], &mut o[..half]);
    for i in 0..half {
        out[2 * i] = e[i];
        out[2 * i + 1] = o[i];
    }
}
static ROTATIONS: LazyLock<[[[f32; 2]; 8]; 3]> = LazyLock::new(|| {
    std::array::from_fn(|p| {
        std::array::from_fn(|i| [cos(2 * i + 1, 16 << p), sin(2 * i + 1, 16 << p)])
    })
});
fn dct4(x: &[f32], out: &mut [f32]) {
    let half = x.len() / 2;
    let rot = &ROTATIONS[x.len().trailing_zeros() as usize - 2];
    let mut u = [0.0; 8];
    let mut v = [0.0; 8];
    for i in 0..half {
        let [c, s] = rot[i];
        let a = x[i];
        let b = x[x.len() - 1 - i];
        u[i] = a * c + b * s;
        v[i] = if x.len() == 4 && i == 1 {
            a * s - b * c
        } else {
            (b * c - a * s) * if i % 2 == 0 { 1.0 } else { -1.0 }
        };
    }
    let mut p = [0.0; 8];
    let mut q = [0.0; 8];
    if half == 2 {
        p[0] = u[0] + u[1];
        p[1] = (u[0] - u[1]) * cos(1, 4);
        q[0] = v[0] + v[1];
        q[1] = (v[0] - v[1]) * cos(1, 4);
    } else {
        dct3(&u[..half], &mut p[..half]);
        dct3(&v[..half], &mut q[..half]);
    }
    out[0] = p[0];
    for i in 1..half {
        out[i * 2 - 1] = p[i] - q[half - i];
        out[i * 2] = p[i] + q[half - i];
    }
    out[x.len() - 1] = -q[0];
}

fn shape(kind: usize, i: usize) -> f32 {
    let long = (PI / 36.0 * (i as f64 + 0.5)).sin() as f32;
    match kind {
        1 => {
            if i < 18 {
                long
            } else if i < 24 {
                1.0
            } else if i < 30 {
                (PI / 12.0 * (i as f64 - 17.5)).sin() as f32
            } else {
                0.0
            }
        }
        2 => {
            if i < 12 {
                (PI / 12.0 * (i as f64 + 0.5)).sin() as f32
            } else {
                0.0
            }
        }
        3 => shape(1, 35 - i),
        _ => long,
    }
}
static SHAPES: LazyLock<[[f32; 36]; 4]> =
    LazyLock::new(|| std::array::from_fn(|k| std::array::from_fn(|i| shape(k, i))));
static WINDOW: LazyLock<[[f32; 16]; 32]> = LazyLock::new(|| {
    std::array::from_fn(|p| {
        std::array::from_fn(|i| {
            let n = p / 2 * 32 + 2 * i + p % 2;
            (if n <= 256 {
                HALF_WINDOW[n]
            } else if n % 64 == 0 {
                HALF_WINDOW[512 - n]
            } else {
                -HALF_WINDOW[512 - n]
            }) as f32
                / 65536.0
        })
    })
});
static LONG_ROT: LazyLock<[[f32; 2]; 6]> =
    LazyLock::new(|| std::array::from_fn(|i| [cos(2 * i + 1, 36), sin(2 * i + 1, 36)]));
pub(super) struct Synth {
    tail: [[f32; 32]; 18],
    history: [[f32; 16]; 64],
    newest: usize,
}
impl Default for Synth {
    fn default() -> Self {
        Self {
            tail: [[0.0; 32]; 18],
            history: [[0.0; 16]; 64],
            newest: 0,
        }
    }
}
impl Synth {
    pub fn render(&mut self, spec: &[f32; 576], kind: usize, mixed: bool, out: &mut Vec<f32>) {
        let mut block = [[0.0; 32]; 36];
        for band in 0..32 {
            let x = &spec[18 * band..18 * band + 18];
            if kind == 2 {
                for w in 0..3 {
                    let tmp = dct6(std::array::from_fn(|i| x[w + 3 * i]));
                    for (p, &sum) in tmp.iter().enumerate() {
                        for j in [if p < 3 { 9 + p } else { p - 3 }, 8 - p] {
                            let fold = if mixed && band < 2 {
                                0.0
                            } else {
                                SHAPES[2][j] * if j < 3 { 1.0 } else { -1.0 }
                            };
                            block[6 + w * 6 + j][band] += sum * fold;
                        }
                    }
                }
                if !mixed {
                    continue;
                }
            }
            let t = dct6(std::array::from_fn(|i| x[3 * i + 1]));
            let a = dct6(std::array::from_fn(|i| x[3 * i] + x[3 * i + 2]));
            let b = dct6(std::array::from_fn(|i| {
                if i % 2 == 0 {
                    x[3 * i] - x[3 * i + 2]
                } else {
                    x[3 * i + 2] - x[3 * i]
                }
            }));
            for q in 0..6 {
                let [c, s] = LONG_ROT[q];
                let p = a[q] * c + b[5 - q] * s;
                let r = b[5 - q] * c - a[q] * s;
                let d = p * 0.5 - t[q];
                let e = r * RT;
                for (place, sum) in [(q, t[q] + p), (11 - q, d + e), (12 + q, d - e)] {
                    for j in [if place < 9 { 27 + place } else { place - 9 }, 26 - place] {
                        let shape = if mixed && band < 2 {
                            SHAPES[0][j]
                        } else if kind == 2 {
                            0.0
                        } else {
                            SHAPES[kind][j]
                        };
                        let v = sum * (shape * if j < 9 { 1.0 } else { -1.0 });
                        if kind == 2 {
                            block[j][band] += v;
                        } else {
                            block[j][band] = v;
                        }
                    }
                }
            }
        }
        for time in 0..18 {
            let values: [f32; 32] = std::array::from_fn(|j| {
                let v = block[time][j] + self.tail[time][j];
                if time % 2 != 0 && j % 2 != 0 { -v } else { v }
            });
            self.tail[time] = block[time + 18];
            let even: [f32; 16] = std::array::from_fn(|i| values[i] + values[31 - i]);
            let odd: [f32; 16] = std::array::from_fn(|i| values[i] - values[31 - i]);
            let mut e = [0.0; 16];
            let mut d = [0.0; 16];
            dct3(&even, &mut e);
            dct4(&odd, &mut d);
            self.newest = (self.newest + 60) & 63;
            let n = self.newest;
            for i in 0..16 {
                self.history[n][i] = if i < 8 {
                    e[8 + i]
                } else if i == 8 {
                    0.0
                } else {
                    -e[24 - i]
                };
                self.history[n + 1][i] = if i < 8 { d[8 + i] } else { -d[23 - i] };
                self.history[n + 2][i] = -e[(8isize - i as isize).unsigned_abs()];
                self.history[n + 3][i] = -d[if i < 8 { 7 - i } else { i - 8 }];
            }
            let mut sums = [[0.0; 16]; 4];
            for p in (0..16).step_by(2) {
                let s0 = (n + 4 * p) & 63;
                let s1 = ((n + 4 * p + 4) & 63) + 2;
                for i in 0..16 {
                    for (k, slot) in [s0, s0 + 1, s1, s1 + 1].into_iter().enumerate() {
                        sums[k][i] += self.history[slot][i] * WINDOW[2 * p + k][i];
                    }
                }
            }
            for i in 0..16 {
                out.push(sums[0][i] + sums[2][i]);
                out.push(sums[1][i] + sums[3][i]);
            }
        }
    }
}
