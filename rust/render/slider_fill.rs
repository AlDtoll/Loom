use super::{
    Batch, Canvas, ColorStop, DisplayList, Draw, Error, Gradient, GradientShape, Kind, Painter,
    Quad, Step, TableRange, list, packed, shape,
};

impl Painter<'_> {
    pub(super) fn slider_fill(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        at: usize,
        end: usize,
    ) -> Result<bool, Error> {
        let commands = &self.scene.commands;
        let Some([body, edge]) = commands
            .get(at..end)
            .and_then(|range| range.first_chunk::<2>())
        else {
            return Ok(false);
        };
        let Step::Border {
            shell: outline,
            stroke,
        } = edge.step
        else {
            return Ok(false);
        };
        if body.element != edge.element
            || stroke.trim.is_some()
            || stroke.dash.count != 0
            || !self
                .layout
                .and_then(|page| page.layout.tree.nodes.get(body.element as usize))
                .is_some_and(|n| matches!(n.kind, Kind::Slider | Kind::ColorPicker))
        {
            return Ok(false);
        }
        match body.step {
            Step::Fill { shell, color } if shell == outline => {
                batch.spend(1)?;
                let quad = Quad {
                    shape: shape(shell),
                    color: packed(color, canvas.alpha),
                    border: stroke.width as f32,
                    border_color: packed(stroke.color, canvas.alpha),
                    gradient: None,
                };
                list(
                    batch,
                    canvas,
                    DisplayList {
                        commands: &[Draw::Quad(0)],
                        quads: &[quad],
                        ..Default::default()
                    },
                    1.,
                )?;
                Ok(true)
            }
            Step::Shade { shell, gradient } if shell == outline => {
                let gradient = self.scene.gradients.get(gradient as usize).ok_or(Error::Index)?;
                let GradientShape::Linear { angle } = gradient.shape else {
                    return Ok(false);
                };
                let source = gradient.stops.slice(&self.scene.stops).ok_or(Error::Index)?;
                if source.is_empty() || shell.frame.width <= 0. || shell.frame.height <= 0. {
                    return Ok(false);
                }
                batch.spend(1)?;
                let stops: Vec<_> = source
                    .iter()
                    .map(|&(at, color)| ColorStop {
                        at: at as f32,
                        color: packed(color, canvas.alpha),
                    })
                    .collect();
                let quad = Quad {
                    shape: shape(shell),
                    color: 0,
                    border: stroke.width as f32,
                    border_color: packed(stroke.color, canvas.alpha),
                    gradient: Some(Gradient {
                        angle: angle as f32,
                        stops: TableRange {
                            start: 0,
                            count: stops.len() as u32,
                        },
                    }),
                };
                list(
                    batch,
                    canvas,
                    DisplayList {
                        commands: &[Draw::Quad(0)],
                        quads: &[quad],
                        stops: &stops,
                        ..Default::default()
                    },
                    1.,
                )?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
