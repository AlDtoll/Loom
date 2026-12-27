use crate::{
    Frame,
    list::Error,
    runtime::{Display, DisplayLayer, Op},
};
use loom_runtime::{
    display::{Command, Scene, Step},
    layout::tree::Kind,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct FieldLabels(HashMap<u32, (Frame, Op)>);

impl FieldLabels {
    pub fn read(scene: &Scene, display: &Display) -> Result<Self, Error> {
        let mut labels = Self::default();
        if scene.commands.iter().any(|cmd| {
            matches!(
                cmd.step,
                Step::Control {
                    kind: Kind::TextField | Kind::SearchField | Kind::TokenField,
                    ..
                }
            )
        }) {
            for (i, layer) in display.layers.iter().enumerate() {
                let end = display
                    .layers
                    .get(i + 1)
                    .map_or(display.ops.len(), |next| next.ops as usize);
                let ops = display
                    .ops
                    .get(layer.ops as usize..end)
                    .ok_or(Error::Index)?;
                if let Some(op) = ops.iter().find(|op| matches!(op, Op::Text { .. })) {
                    labels.0.insert(layer.instance, (layer.frame, *op));
                }
            }
        }
        Ok(labels)
    }

    pub fn at(&self, instance: u32, frame: Frame) -> Option<Op> {
        let &(base, op) = self.0.get(&instance)?;
        if base == frame {
            return Some(op);
        }
        match op {
            Op::Text { frame: area, color, align } => {
                let left = area.x - base.x;
                let top = area.y - base.y;
                let right = ((base.x + base.width) - (area.x + area.width)).max(0.);
                let bottom = ((base.y + base.height) - (area.y + area.height)).max(0.);
                Some(Op::Text {
                    frame: Frame {
                        x: frame.x + left,
                        y: frame.y + top,
                        width: (frame.width - left - right).max(0.),
                        height: (frame.height - top - bottom).max(0.),
                    },
                    color,
                    align,
                })
            }
            _ => Some(op),
        }
    }
}

pub(crate) fn visit_text(
    display: &Display,
    mut visit: impl FnMut(&DisplayLayer, Op) -> Result<(), Error>,
) -> Result<(), Error> {
    if !display.is_complete()
        || display.layers.len() > crate::list::MAX_COMMANDS
        || display.ops.len() > crate::list::MAX_COMMANDS
    {
        return Err(Error::Limit);
    }
    let Some(scene) = display.drawing() else {
        return super::page_paint::visible_ops(display, visit);
    };
    if scene.commands.len() > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    let fields = FieldLabels::read(scene, display)?;
    for &Command {
        element,
        instance,
        step,
    } in &scene.commands
    {
        let (frame, op) = match step {
            Step::Content(op @ Op::Text { frame, .. }) => (frame, op),
            Step::Control {
                kind: Kind::TextField | Kind::SearchField | Kind::TokenField,
                frame,
            } => match fields.at(instance, frame) {
                Some(op) => (frame, op),
                None => continue,
            },
            _ => continue,
        };
        let layer = DisplayLayer {
            element,
            instance,
            frame,
            clip: frame,
            opacity: 1.,
            ops: 0,
        };
        visit(&layer, op)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Align;

    #[test]
    fn field_label_tracks_animated_control_frame() {
        let base = Frame { x: 70., y: 20., width: 200., height: 30. };
        let area = Frame { x: 78., y: 20., width: 184., height: 30. };
        let animated = Frame { x: 40., y: 20., width: 230., height: 30. };
        let mut display = Display::default();
        display.layers.push(DisplayLayer {
            element: 1,
            instance: 5,
            frame: base,
            clip: base,
            opacity: 1.,
            ops: 0,
        });
        display.ops.push(Op::Text { frame: area, color: [1.; 4], align: Align::Start });
        let mut scene = Scene::default();
        scene.commands.push(Command {
            element: 1,
            instance: 5,
            step: Step::Control { kind: Kind::TextField, frame: animated },
        });
        let labels = FieldLabels::read(&scene, &display).unwrap();
        assert_eq!(
            labels.at(5, animated),
            Some(Op::Text {
                frame: Frame { x: 48., y: 20., width: 214., height: 30. },
                color: [1.; 4],
                align: Align::Start,
            })
        );
        assert_eq!(
            labels.at(5, base),
            Some(Op::Text { frame: area, color: [1.; 4], align: Align::Start })
        );
    }
}
