use super::{
    Affine, BLACK, Batch, BoxShape, Canvas, Error, Frame, clipped, host, layer, moved, packed,
};
use loom_render::drawing::glass_wave::{Crest, Sample};

struct Path(Affine);
impl Path {
    fn point(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        let (x, y) = self.0.apply(x, y);
        [x as f32, y as f32]
    }
    fn begin(&self, p: [f64; 2]) {
        let [x, y] = self.point(p);
        host::loom_path_begin();
        host::loom_path_move(x, y);
    }
    fn line(&self, x: f64, y: f64) {
        let [x, y] = self.point([x, y]);
        host::loom_path_line(x, y);
    }
    fn cubic(&self, a: [f64; 2], b: [f64; 2], end: [f64; 2]) {
        let [ax, ay] = self.point(a);
        let [bx, by] = self.point(b);
        let [x, y] = self.point(end);
        host::loom_path_cubic(ax, ay, bx, by, x, y);
    }
    fn edge(&self, crest: &Crest, dy: f64) {
        let lower = |[x, y]: [f64; 2]| [x, y + dy];
        for a in crest.arcs.iter().rev() {
            self.cubic(lower(a.into), lower(a.out), lower(a.start));
        }
    }
    fn shadow(&self, crest: &Crest, width: f64, x: f64, rest: f64, alpha: f64) {
        const STEPS: [f64; 9] = [
            -1.593, -0.967, -0.589, -0.282, 0., 0.282, 0.589, 0.967, 1.593,
        ];
        for (i, step) in STEPS.into_iter().enumerate() {
            let dy = 2. + step * 6.;
            let side = rest + dy.max(0.);
            let left = x * (1. - (i as f64 + 0.5) / STEPS.len() as f64 / 2.);
            self.begin([width - x, rest]);
            self.line(width - left, rest);
            self.line(width - left, side);
            self.line(width - x, side);
            self.line(width - x, rest + dy);
            self.edge(crest, dy);
            self.line(x, side);
            self.line(left, side);
            self.line(left, rest);
            self.line(x, rest);
            host::loom_path_close();
            host::loom_path_fill(packed(BLACK, 0.07 / STEPS.len() as f64 * alpha), false);
        }
    }
    fn outline(&self, crest: &Crest, width: f64, x: f64, rest: f64) {
        let y = rest.min(width) * 0.5;
        let k = 0.4477152501;
        self.begin([x, 0.]);
        self.line(width - x, 0.);
        self.cubic([width - x * k, 0.], [width, y * k], [width, y]);
        self.line(width, rest - y);
        self.cubic(
            [width, rest - y * k],
            [width - x * k, rest],
            [width - x, rest],
        );
        self.edge(crest, 0.);
        self.cubic([x * k, rest], [0., rest - y * k], [0., rest - y]);
        self.line(0., y);
        self.cubic([0., y * k], [x * k, 0.], [x, 0.]);
    }
}

fn paint(batch: &mut Batch<'_>, canvas: Canvas, frame: Frame, wave: &Sample) -> Result<(), Error> {
    clipped(
        batch,
        canvas,
        BoxShape {
            frame,
            ..Default::default()
        },
        |_| {
            let path = Path(moved(frame.x, frame.y).then(canvas.t));
            let angle = canvas.t.b.atan2(canvas.t.a) * 180. / std::f64::consts::PI + 90.;
            let [mut first, mut last] = wave.colors;
            first[3] = 1.;
            last[3] = 1.;
            for (i, crest) in wave.crests.iter().enumerate() {
                if wave.disc {
                    let Some(arc) = crest.arcs.first() else {
                        continue;
                    };
                    path.begin(arc.start);
                    for arc in &crest.arcs {
                        path.cubic(arc.out, arc.into, arc.end);
                    }
                } else {
                    if i == 0 {
                        path.shadow(crest, frame.width, wave.edge, wave.rest, canvas.alpha);
                    }
                    path.outline(crest, frame.width, wave.edge, wave.rest);
                }
                host::loom_path_close();
                let [from, to] = crest.range;
                let span = (to - from).max(0.001);
                let alpha = crest.opacity * canvas.alpha;
                host::loom_gradient(angle as f32);
                host::loom_gradient_stop((-from / span) as f32, packed(first, alpha));
                host::loom_gradient_stop(
                    ((frame.width * 2. - from) / span) as f32,
                    packed(last, alpha),
                );
                host::loom_path_fill(0, false);
            }
            Ok(())
        },
    )
}

pub(super) fn draw(
    batch: &mut Batch<'_>,
    canvas: Canvas,
    frame: Frame,
    wave: &Sample,
) -> Result<(), Error> {
    if frame.width <= 0. || frame.height <= 0. {
        return Ok(());
    }
    if canvas.alpha < 1. && layer::loom_fade_begin() {
        let result = paint(
            batch,
            Canvas {
                alpha: 1.,
                ..canvas
            },
            frame,
            wave,
        );
        let done = layer::loom_fade_end(canvas.alpha as f32);
        result?;
        if done {
            return Ok(());
        }
    }
    paint(batch, canvas, frame, wave)
}
