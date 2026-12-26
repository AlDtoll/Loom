use std::f64::consts::PI;

#[derive(Clone, Copy, Default)]
struct Point {
    real: f32,
    imaginary: f32,
}

impl Point {
    fn phase(angle: f64, scale: f64) -> Self {
        Self {
            real: (angle.cos() * scale) as f32,
            imaginary: (angle.sin() * scale) as f32,
        }
    }

    fn turned(self, other: Self) -> Self {
        Self {
            real: self.real * other.real - self.imaginary * other.imaginary,
            imaginary: self.real * other.imaginary + self.imaginary * other.real,
        }
    }

    fn sum(self, other: Self) -> Self {
        Self {
            real: self.real + other.real,
            imaginary: self.imaginary + other.imaginary,
        }
    }

    fn difference(self, other: Self) -> Self {
        Self {
            real: self.real - other.real,
            imaginary: self.imaginary - other.imaginary,
        }
    }
}

pub(crate) struct Transform {
    twists: Vec<[Point; 4]>,
    roots: Vec<[Point; 4]>,
    order: Vec<usize>,
    points: Vec<[Point; 4]>,
}

impl Transform {
    pub(crate) fn new(size: usize, divisor: f64) -> Option<Self> {
        if !(32..=4096).contains(&size) || !size.is_power_of_two() || divisor <= 0.0 {
            return None;
        }
        let count = size / 8;
        let scale = 1.0 / divisor.sqrt();
        let twists = (0..count)
            .map(|i| {
                std::array::from_fn(|lane| {
                    Point::phase(PI / size as f64 * ((i * 4 + lane) as f64 + 0.125), scale)
                })
            })
            .collect();
        let mut roots = Vec::with_capacity(count - 1);
        let mut span = 1;
        while span < count {
            for i in 0..span {
                roots.push(std::array::from_fn(|lane| {
                    let index = (i * 4 + lane) * (count / 2 / span);
                    Point::phase(2.0 * PI * index as f64 / (size / 2) as f64, 1.0)
                }));
            }
            span *= 2;
        }
        let width = count.trailing_zeros();
        let order = (0..count)
            .map(|i| i.reverse_bits() >> (usize::BITS - width))
            .collect();
        Some(Self {
            twists,
            roots,
            order,
            points: vec![[Point::default(); 4]; count],
        })
    }

    pub(crate) fn inverse(&mut self, spectrum: &[f32], output: &mut [f32]) -> Option<()> {
        let count = self.points.len();
        let size = count * 8;
        let spectrum = spectrum.get(..size)?;
        let output = output.get_mut(..2 * size)?;
        for i in 0..count / 4 {
            for lane in 0..4 {
                let point = |index: usize| {
                    Point {
                        real: spectrum[size - 1 - (index * 4 + lane) * 2],
                        imaginary: spectrum[(index * 4 + lane) * 2],
                    }
                    .turned(self.twists[index][lane])
                };
                let even = point(i);
                let odd = point(i + count / 2);
                let later = point(i + count / 4);
                let latest = point(i + 3 * count / 4);
                let a = even.sum(odd);
                let b = later.sum(latest);
                let c = even.difference(odd);
                let d = later.difference(latest);
                let d = Point {
                    real: -d.imaginary,
                    imaginary: d.real,
                };
                self.points[self.order[i * 4 + lane]] =
                    [a.sum(b), c.sum(d), a.difference(b), c.difference(d)];
            }
        }
        let mut span = 1;
        while span < count {
            for start in (0..count).step_by(2 * span) {
                for i in 0..span {
                    for lane in 0..4 {
                        let low = self.points[start + i][lane];
                        let high = self.points[start + i + span][lane]
                            .turned(self.roots[span - 1 + i][lane]);
                        self.points[start + i][lane] = low.sum(high);
                        self.points[start + i + span][lane] = low.difference(high);
                    }
                }
            }
            span *= 2;
        }
        for (point, twist) in self.points.iter_mut().zip(&self.twists) {
            for lane in 0..4 {
                point[lane] = point[lane].turned(twist[lane]);
            }
        }
        for i in 0..count / 2 {
            let inner = self.points[count / 2 + i];
            let mirrored = self.points[count / 2 - 1 - i];
            let outer = self.points[i];
            let last = self.points[count - 1 - i];
            for lane in 0..4 {
                let k = i * 8 + lane * 2;
                let m = 3 - lane;
                output[k] = inner[lane].imaginary;
                output[k + 1] = -mirrored[m].real;
                output[count * 4 + k] = outer[lane].real;
                output[count * 4 + k + 1] = -last[m].imaginary;
                output[count * 8 + k] = inner[lane].real;
                output[count * 8 + k + 1] = -mirrored[m].imaginary;
                output[count * 12 + k] = -outer[lane].imaginary;
                output[count * 12 + k + 1] = last[m].real;
            }
        }
        Some(())
    }
}
