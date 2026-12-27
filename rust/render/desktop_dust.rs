use super::{Batch, BoxShape, Error, Frame, LoomSpeck, Quad, flush_specks, placement, rect, solids, stage};
use loom_render::{
    geometry::{Affine, Edges},
    runtime::{Display, Rgba, Speck, packed},
};

const SIDE: f64 = 10. / 9.;

struct Random(u64);

impl Random {
    fn new(stream: u64, number: i64) -> Self {
        Self(
            stream.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (number as u64).wrapping_mul(0xd1b5_4a32_d192_ed03),
        )
    }

    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / 9007199254740992.
    }
}

fn twinkle(age: f64) -> f64 {
    if age < 0.25 {
        0.
    } else if age < 0.5 {
        (age - 0.25) * 4.
    } else {
        1. - (age - 0.5) * 4.
    }
}

fn area(word: Frame) -> f64 {
    (word.width - 4.) * (word.height - 4.)
}

fn specks(
    word: Frame,
    stream: u64,
    rate: f64,
    time: f64,
    mut draw: impl FnMut(Frame, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let births = area(word) * rate;
    let last = (time * births).floor() as i64;
    let first = ((time - 1.) * births).floor() as i64;
    if first >= last {
        return Ok(());
    }
    if last.saturating_sub(first) > 6001 {
        return Err(Error::Limit);
    }
    for number in first + 1..=last {
        let mut random = Random::new(stream, number);
        let age = time - number as f64 / births;
        let left = word.x + 2. + random.unit() * (word.width - 4.);
        let top = word.y + 2. + random.unit() * (word.height - 4.);
        let angle = random.unit() * std::f64::consts::TAU;
        let travel = (random.unit() * 2. - 1.) * 10. * age;
        let alpha = (random.unit() + 0.5 + twinkle(age)).min(1.);
        if alpha <= 0. {
            continue;
        }
        let (sin, cos) = angle.sin_cos();
        let x = left + cos * travel - SIDE / 2.;
        let y = top + sin * travel - SIDE / 2.;
        if x >= word.x
            && y >= word.y
            && x + SIDE <= word.x + word.width
            && y + SIDE <= word.y + word.height
        {
            draw(
                Frame {
                    x,
                    y,
                    width: SIDE,
                    height: SIDE,
                },
                alpha,
            )?;
        }
    }
    Ok(())
}

fn avoids_corners(batch: &Batch<'_>, area: Frame, scale: f64) -> bool {
    if batch.depth == 0 {
        return true;
    }
    let edges = Edges::frame(area).device(scale, false);
    let padded = Edges {
        left: edges.left - 1.,
        top: edges.top - 1.,
        right: edges.right + 1.,
        bottom: edges.bottom + 1.,
    };
    batch.clips[..batch.depth].iter().all(|clip| {
        let shared = padded.intersect(clip.rect);
        !shared.positive() || !clip.reaches(shared)
    })
}

pub(super) fn paint(
    batch: &mut Batch<'_>,
    display: &Display,
    words: &[Frame],
    transform: Affine,
    color: Rgba,
    opacity: f64,
) -> Result<(), Error> {
    if words.is_empty() {
        return Ok(());
    }
    let (size, _) = display.surface().ok_or(Error::Surface)?;
    let time = if crate::desktop::window::loom_host_active() {
        display
            .drawing()
            .and_then(|scene| scene.frame_time())
            .unwrap_or(0.)
    } else {
        0.
    };
    let visible = words.iter().copied().filter(|word| {
        let rect = transform.bounds(*word);
        word.width > 4.
            && word.height > 4.
            && rect.x < size.width
            && rect.y < size.height
            && rect.x + rect.width > 0.
            && rect.y + rect.height > 0.
    });
    let total: f64 = visible.clone().map(area).sum();
    let rate = (6000. / total.max(1.)).min(0.35);
    let straight = transform.b == 0.
        && transform.c == 0.
        && transform.a > 0.
        && transform.d > 0.;
    let (scale, visible_clip) = stage(|s| (f64::from(s.scale), s.visible_clip(None)));
    let mut dots = if straight && visible_clip.is_some() {
        stage(|s| s.take_specks())
    } else {
        Vec::new()
    };
    let result = (|| {
        for (index, word) in visible.enumerate() {
            let fast = straight && avoids_corners(batch, transform.bounds(word), scale);
            if !fast {
                flush_specks(&mut dots);
            }
            specks(word, index as u64 + 1, rate, time, |frame, alpha| {
                batch.spend(1)?;
                let ink = packed(color, alpha * opacity);
                if fast {
                    if let Some(area) = visible_clip {
                        let [x, y, w, h] = placement(transform.bounds(frame));
                        if rect(x, y, w, h).intersects(&area) {
                            dots.push(LoomSpeck { x, y, w, h, color: ink });
                        }
                    }
                    Ok(())
                } else {
                    batch.exact_quad(
                        Quad {
                            shape: BoxShape {
                                frame,
                                ..Default::default()
                            },
                            color: ink,
                            ..Default::default()
                        },
                        transform,
                        1.,
                    )
                }
            })?;
        }
        flush_specks(&mut dots);
        Ok(())
    })();
    stage(|s| s.return_specks(dots));
    result
}

pub(super) fn media(
    batch: &mut Batch<'_>,
    specks: &[Speck],
    transform: Affine,
    opacity: f64,
) -> Result<(), Error> {
    let straight = transform.b == 0.
        && transform.c == 0.
        && transform.a > 0.
        && transform.d > 0.;
    batch.spend(specks.len())?;
    let parts = specks.iter().map(|speck| {
        let frame = Frame { x: speck.x, y: speck.y, width: speck.side, height: speck.side };
        (frame, packed([1.; 4], speck.alpha * opacity))
    });
    if straight && batch.depth == 0 {
        let mut dots = parts.map(|(frame, ink)| (transform.bounds(frame), ink)).peekable();
        if dots.peek().is_some() {
            solids(None, dots);
        }
        return Ok(());
    }
    if straight {
        let (scale, visible_clip) = stage(|s| (f64::from(s.scale), s.visible_clip(None)));
        let mut dots = if visible_clip.is_some() {
            stage(|s| s.take_specks())
        } else {
            Vec::new()
        };
        let result = (|| {
            for (frame, color) in parts {
                let area = transform.bounds(frame);
                if avoids_corners(batch, area, scale) {
                    if let Some(clip) = visible_clip {
                        let [x, y, w, h] = placement(area);
                        if rect(x, y, w, h).intersects(&clip) {
                            dots.push(LoomSpeck { x, y, w, h, color });
                        }
                    }
                } else {
                    flush_specks(&mut dots);
                    let quad = Quad { shape: BoxShape { frame, ..Default::default() }, color, ..Default::default() };
                    batch.exact_quad(quad, transform, 1.)?;
                }
            }
            flush_specks(&mut dots);
            Ok(())
        })();
        stage(|s| s.return_specks(dots));
        return result;
    }
    parts.into_iter().try_for_each(|(frame, color)| {
        let quad = Quad { shape: BoxShape { frame, ..Default::default() }, color, ..Default::default() };
        batch.exact_quad(quad, transform, 1.)
    })
}
