use super::super as host;
use super::{
    Batch, BoxShape, Command, DisplayList, Error, MAX_COMMANDS, Quad, layer, placement, stage,
};
use loom_render::runtime::{DisplayLayer, Op, RuntimeFrame, packed, rectangle};

pub(super) fn submit(frame: RuntimeFrame<'_>, effects: bool) -> Result<(), Error> {
    let display = frame.display;
    if display.ops.len() >= 32
        && let Some(first) = display.layers.first()
        && display
            .layers
            .iter()
            .all(|layer| layer.clip == first.clip && layer.opacity == 1.)
        && display
            .ops
            .iter()
            .all(|op| matches!(op,Op::Fill{radius:0.,ellipse:false,color,..} if color[3]==1.))
    {
        super::solids(
            Some(first.clip),
            display.ops.iter().map(|op| {
                let Op::Fill { frame, color, .. } = *op else {
                    unreachable!()
                };
                (frame, packed(color, 1.))
            }),
        );
        return Ok(());
    }
    let mut batch = Batch::new(DisplayList::default(), effects);
    let mut i = 0;
    while i < display.layers.len() {
        stage(|s| {
            while let Some(layer) = display.layers.get(i) {
                let ops = display.ops(i);
                let alpha = layer.opacity.clamp(0., 1.);
                if !ops.is_empty() && alpha > 0. {
                    if (ops.len() > 1 && alpha < 1.)
                        || !ops
                            .iter()
                            .all(|op| matches!(op, Op::Fill { .. } | Op::Stroke { .. }))
                    {
                        break;
                    }
                    let [x, y, w, h] = placement(layer.clip);
                    let clip = host::rect(x, y, w, h);
                    let clip = s.clips.last().map_or(clip, |c| c.intersect(&clip));
                    s.clips.push(clip);
                    for &op in ops {
                        if let Some(q) = rectangle(op, alpha) {
                            batch.emit(s, q, 1., [0., 1.]);
                        }
                    }
                    s.clips.pop();
                }
                i += 1;
            }
        });
        let Some(layer) = display.layers.get(i) else {
            break;
        };
        let ops = display.ops(i);
        let [x, y, w, h] = placement(layer.clip);
        host::loom_clip_push(x, y, w, h);
        let alpha = layer.opacity.clamp(0., 1.);
        let group = alpha < 1. && ops.len() > 1 && layer::loom_fade_begin();
        if group {
            draw(&mut batch, frame, layer, ops, 1.)?;
        }
        if !group || !layer::loom_fade_end(alpha as f32) {
            draw(&mut batch, frame, layer, ops, alpha)?;
        }
        host::loom_clip_pop();
        i += 1;
    }
    Ok(())
}

fn draw(
    batch: &mut Batch<'_>,
    input: RuntimeFrame<'_>,
    layer: &DisplayLayer,
    ops: &[Op],
    opacity: f64,
) -> Result<(), Error> {
    let resources = input.resources;
    for &op in ops {
        if let Some(q) = rectangle(op, opacity) {
            stage(|s| batch.emit(s, q, 1., [0., 1.]));
            continue;
        }
        match op {
            Op::Corners { frame, color } => {
                let (radii, smooth) = resources.corners(layer)?;
                if !radii.iter().all(|r| r.is_finite() && *r >= 0.) {
                    return Err(Error::Geometry);
                }
                let q = Quad {
                    shape: BoxShape {
                        frame,
                        radii,
                        smooth,
                    },
                    color: packed(color, opacity),
                    ..Default::default()
                };
                stage(|s| batch.emit(s, q, 1., [0., 1.]));
            }
            Op::Picture { frame, radius } => {
                let mut image = resources.picture(layer, frame)?;
                image.shape.frame = frame;
                image.shape.radii = [radius.max(0.) as f32; 4];
                let list = DisplayList {
                    commands: &[Command::Picture(0)],
                    pictures: &[image],
                    ..Default::default()
                };
                list.validate()?;
                batch.picture(image, opacity)?;
            }
            Op::Text {
                frame,
                color,
                align,
            } => {
                let lines = resources.text(layer, frame, color, align)?;
                batch.spend(lines.len())?;
                for &line in lines {
                    if !line.valid() {
                        return Err(Error::Geometry);
                    }
                    batch.text(line, opacity)?;
                }
            }
            Op::Vector {
                frame,
                picture,
                color,
                tint,
            } => {
                let list = resources.vector(layer, frame, picture, color, tint)?;
                if list.commands.len() > batch.remaining.min(MAX_COMMANDS) {
                    return Err(Error::Limit);
                }
                list.validate()?;
                let mut nested = Batch::new(list, batch.effects);
                nested.remaining = batch.remaining;
                nested.draw(list.commands, opacity)?;
                batch.remaining = nested.remaining;
            }
            Op::Fill { .. } | Op::Stroke { .. } => unreachable!(),
        }
    }
    Ok(())
}
