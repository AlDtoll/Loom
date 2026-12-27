use super::{Affine, Frame};

const NEAR: f64 = 1e-6;
const MOST_PIXELS: f64 = 8e6;
const LONGEST_SIDE: f64 = 4000.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection(pub [f64; 9]);

impl Projection {
    pub fn flat(t: Affine) -> Self {
        Self([t.a, t.b, 0., t.c, t.d, 0., t.tx, t.ty, 1.])
    }

    pub fn around(m: [f64; 16], [x, y]: [f64; 2]) -> Self {
        let own = Self([m[0], m[1], m[3], m[4], m[5], m[7], m[12], m[13], m[15]]);
        Self::flat(super::moved(-x, -y)).then(own).then(Self::flat(super::moved(x, y)))
    }

    pub fn then(self, next: Self) -> Self {
        let (a, b) = (self.0, next.0);
        Self(std::array::from_fn(|i| {
            let (row, column) = (i / 3 * 3, i % 3);
            a[row] * b[column] + a[row + 1] * b[column + 3] + a[row + 2] * b[column + 6]
        }))
    }

    pub fn affine(self) -> Option<Affine> {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        (p == 0. && q == 0. && r > 0.).then(|| Affine { a: a / r, b: b / r, c: c / r, d: d / r, tx: tx / r, ty: ty / r })
    }

    pub fn is_finite(self) -> bool {
        self.0.iter().all(|&v| (v as f32).is_finite())
    }

    fn stretch(self, part: Frame) -> f64 {
        let [a, b, p, c, d, q, tx, ty, r] = self.0;
        let (right, bottom) = (part.x + part.width, part.y + part.height);
        let corners = [[part.x, part.y], [right, part.y], [right, bottom], [part.x, bottom]];
        corners.into_iter().fold(0., |most: f64, [x, y]| {
            let w = (x * p + y * q + r).max(NEAR);
            let (u, v) = ((x * a + y * c + tx) / w, (x * b + y * d + ty) / w);
            most.max((a - u * p).hypot(b - v * p) / w).max((c - u * q).hypot(d - v * q) / w)
        })
    }

    pub fn raster(self, part: Frame, device: f64) -> f64 {
        let most = (MOST_PIXELS / (part.width * part.height)).sqrt().min(LONGEST_SIDE / part.width.max(part.height)) / device;
        most.min(((self.stretch(part) * 4.).ceil() / 4.).max(0.25))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_turned_in_depth_grows_at_its_near_side_and_a_flat_one_stays_affine() {
        let card = Frame { x: 10., y: 0., width: 100., height: 50. };
        let flat = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 3., 4., 0., 1.];
        let moved = Projection::around(flat, [60., 25.]).affine().unwrap();
        assert_eq!((moved.a, moved.tx, moved.ty), (1., 3., 4.));
        let (sine, cosine) = 1_f64.sin_cos();
        let deep = [cosine, 0., -sine, sine / 400., 0., 1., 0., 0., sine, 0., cosine, -cosine / 400., 0., 0., 0., 1.];
        let turned = Projection::around(deep, [60., 25.]);
        assert!(turned.affine().is_none() && turned.is_finite());
        let [left, right] = [10., 110.].map(|x| x * turned.0[2] + turned.0[8]);
        assert!(((left + right) / 2. - 1.).abs() < 1e-12 && left != right);
        assert_eq!(turned.raster(card, 2.) * 4. % 1., 0.);
        assert!(turned.raster(Frame { width: 1e5, ..card }, 2.) < 0.03);
    }
}
