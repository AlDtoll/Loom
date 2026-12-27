use super::{Error, Frame, Label, MAX_COMMANDS, Snapshot, StepFills, packed};
use crate::{
    TableRange,
    geometry::Affine,
    list::{Command, Layer, Path, PathStyle},
};
use loom_runtime::display::ChartSource;

impl StepFills {
    fn chart_colors(snapshot: &Snapshot<'_, '_>, colors: &[String]) -> Vec<u32> {
        let theme = &snapshot.layout.theme;
        let fallback = [
            0x3497edff, 0xf34c44ff, 0x4bd964ff, 0xfac737ff, 0xaf52deff, 0xff9500ff, 0x30b0c7ff,
            0xff2d55ff,
        ];
        colors
            .iter()
            .enumerate()
            .map(|(i, s)| {
                theme
                    .resolve_color(s)
                    .map_or(fallback[i % 8], |color| packed(color, 1.))
            })
            .collect()
    }

    pub fn step_preview(
        source: &ChartSource<'_>,
        snapshot: &Snapshot<'_, '_>,
        frame: Frame,
    ) -> Result<Option<Self>, Error> {
        use crate::list::{BoxShape, Shadow};
        let area = Frame {
            x: frame.x + 16.,
            y: frame.y + 1.,
            width: frame.width - 32.,
            height: frame.height - 2.,
        };
        let theme = &snapshot.layout.theme;
        let dark = theme.dark;
        let Some(preview) = source
            .stroke_preview(area, snapshot.layout.layout.scale.max(1.), dark)
            .map_err(|_| Error::Index)?
        else {
            return Ok(None);
        };
        let mut drawing = Self::default();
        let colors = Self::chart_colors(snapshot, &preview.colors);
        for (index, points) in preview.strokes {
            if let Some(&color) = colors.get(index) {
                drawing.chart_line(
                    area,
                    points.iter().map(|p| (p.x, p.y)),
                    color,
                    source.mitered_stroke(),
                    true,
                )?;
            }
        }
        let glass = preview.glass;
        let radius: f32 = if glass { 9. } else { 6. };
        let fitted = |width: f64| radius.min((width.min(area.height).max(0.) * 0.5) as f32);
        let lo = area.width * preview.lower;
        let hi = area.width * preview.upper;
        let mut tint = theme.token("track");
        tint[3] = if glass { 0.64 } else { 0.4 };
        let tint = packed(tint, 1.);
        drawing.rect(
            Frame {
                width: lo + 10.,
                ..area
            },
            tint,
            fitted(lo + 10.),
        );
        drawing.rect(
            Frame {
                x: area.x + hi - 10.,
                width: area.width - hi + 10.,
                ..area
            },
            tint,
            fitted(area.width - hi + 10.),
        );
        drawing.chart_clip(Layer::RoundedClip(BoxShape {
            frame: area,
            radii: [radius; 4],
            smooth: false,
        }));
        let selection = Frame {
            x: area.x + lo,
            width: (hi - lo).max(0.),
            ..area
        };
        drawing.rect(selection, 0, fitted(selection.width));
        if let Some(border) = drawing.quads.last_mut() {
            border.border = 1.5;
            border.border_color = if dark { 0x354659ff } else { 0xcad4deff };
        }
        let (width, height, round) = if glass {
            (8., (area.height - 8.).max(0.), 4.)
        } else {
            (2., 16., 1.)
        };
        let y = area.y + ((area.height - height) * 0.5).floor();
        for x in [selection.x + 4., selection.x + selection.width - 4. - width] {
            let handle = Frame {
                x,
                y,
                width,
                height,
            };
            if glass {
                drawing
                    .commands
                    .push(Command::Shadow(drawing.shadows.len() as u32));
                drawing.shadows.push(Shadow {
                    shape: BoxShape {
                        frame: handle,
                        radii: [round; 4],
                        smooth: false,
                    },
                    offset: [0., 0.5],
                    blur: 1.5,
                    spread: 0.,
                    inset: false,
                    color: packed([0., 0., 0., if dark { 0.35 } else { 0.18 }], 1.),
                });
            }
            let color = if !glass {
                0xffffffff
            } else if dark {
                0x00000057
            } else {
                0xfffffff0
            };
            drawing.rect(handle, color, round);
            if glass && let Some(rim) = drawing.quads.last_mut() {
                rim.border = 0.5;
                rim.border_color = if dark { 0xffffff33 } else { 0x0000001a };
            }
        }
        Ok(Some(drawing))
    }

    fn chart_line(
        &mut self,
        area: Frame,
        points: impl ExactSizeIterator<Item = (f64, f64)>,
        color: u32,
        mitered: bool,
        preview: bool,
    ) -> Result<(), Error> {
        if points.len() < 2 {
            return Ok(());
        }
        if points.len() > MAX_COMMANDS.saturating_sub(self.verbs.len()) {
            return Err(Error::Limit);
        }
        let count = points.len() as u32;
        self.commands.push(Command::Path(self.paths.len() as u32));
        self.paths.push(Path {
            verbs: TableRange {
                start: self.verbs.len() as u32,
                count,
            },
            coordinates: TableRange {
                start: self.coordinates.len() as u32,
                count: count * 2,
            },
            transform: Affine::IDENTITY,
            color,
            gradient: None,
            style: PathStyle::Stroke {
                width: if preview && !mitered { 1. } else { 2. },
                miter: 10.,
                cap: u32::from(!mitered),
                join: u32::from(!mitered),
                dash: TableRange::default(),
            },
        });
        for (index, (x, y)) in points.enumerate() {
            self.verbs.push(u8::from(index != 0));
            self.coordinates
                .extend([(area.x + x) as f32, (area.y + y) as f32]);
        }
        Ok(())
    }
    fn chart_clip(&mut self, clip: Layer) {
        if !self.commands.is_empty() {
            self.commands.insert(
                0,
                Command::Group {
                    layer: self.layers.len() as u32,
                    children: self.commands.len() as u32,
                },
            );
            self.layers.push(clip);
        }
    }

    pub fn step_chart(
        source: &ChartSource<'_>,
        snapshot: &Snapshot<'_, '_>,
        frame: Frame,
        mut line: impl FnMut(&str, f32, f32) -> Result<Label, Error>,
    ) -> Result<Option<Self>, Error> {
        let theme = &snapshot.layout.theme;
        let scale = snapshot.layout.layout.scale.max(1.);
        let Some(chart) = source
            .stroke_chart(frame, scale, theme.dark)
            .map_err(|_| Error::Index)?
        else {
            return Ok(None);
        };
        let mut drawing = Self::default();
        let area = chart.plot;
        let secondary = packed(theme.token("secondary"), 1.);
        let colors = Self::chart_colors(snapshot, &chart.colors);
        if chart.strokes.len() + chart.vertical.len() * 2 + chart.horizontal.len() + 5
            > MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        for (index, points) in chart.strokes {
            if let Some(&color) = colors.get(index) {
                drawing.chart_line(
                    area,
                    points.iter().map(|p| (p.x, p.y)),
                    color,
                    source.mitered_stroke(),
                    false,
                )?;
            }
        }
        drawing.chart_clip(Layer::Clip(Frame {
            x: area.x - 16.,
            y: area.y - 1.,
            width: area.width + 32.,
            height: area.height + 2.,
        }));
        let (grid, baseline) = if source.mitered_stroke() && !chart.dual_axis {
            let bar = if theme.dark { 0xbacce173 } else { 0x25252933 };
            (bar, bar)
        } else if theme.dark {
            (0x8596ab33, 0xbacce173)
        } else {
            (0x182d3b1a, 0x182d3b59)
        };
        let pixel = 1. / scale;
        let end = area.y + area.height;
        let strip = |y| Frame {
            x: area.x,
            y: y - pixel / 2.,
            width: area.width,
            height: pixel,
        };
        for &(y, _, right, _) in &chart.vertical {
            let y = (y * scale).ceil() / scale;
            if !right && y < end - 2. && y >= area.y - pixel {
                drawing.rect(strip(y), grid, 0.);
            }
        }
        drawing.rect(strip(end), baseline, 0.);
        for (y, value, right, series) in &chart.vertical {
            if *y < area.y || *y > end {
                continue;
            }
            let label = line(value, 11., 400.)?;
            let tint = series
                .and_then(|i| colors.get(i).copied())
                .unwrap_or(secondary);
            let x = area.x
                + if *right {
                    area.width - (label.width + 2.).ceil()
                } else {
                    0.
                };
            drawing.label(label, x + 0.5, y - 18.5, tint);
        }
        for (x, value) in &chart.horizontal {
            let label = line(value, 11., 400.)?;
            let x = x - (label.width + 2.).ceil() + 1.5;
            drawing.label(label, x, end + 6.5, secondary);
        }
        if !chart.title.is_empty() {
            let label = line(&chart.title, 14., 700.)?;
            let x = frame.x + ((frame.width - (label.width + 2.).ceil()) * 0.5).floor() + 0.5;
            let y = frame.y
                + ((40. - (label.height + (label.height * 0.12).floor() + 2.).ceil()) * 0.5)
                    .floor()
                - 0.5;
            drawing.label(label, x, y, packed(theme.token("text"), 1.));
        }
        if let Some((value, glass)) = chart.zoom {
            let label = line(&value, 12., 600.)?;
            let button = Frame {
                x: frame.x + 12.,
                y: frame.y + 7.,
                width: (label.width + 2.).ceil() + 20.,
                height: 26.,
            };
            if glass {
                let (fill, rim) = if theme.dark {
                    (0xffffff1f, 0xffffff29)
                } else {
                    (0x0000000f, 0x00000014)
                };
                drawing.rect(button, fill, 13.);
                if let Some(quad) = drawing.quads.last_mut() {
                    quad.border = 1.;
                    quad.border_color = rim;
                }
            }
            let tint = packed(theme.token(if glass { "text" } else { "accent" }), 1.);
            let height = (label.height + (label.height * 0.12).floor() + 2.).ceil();
            let y = button.y + ((button.height - height) * 0.5).floor() + 0.5;
            drawing.label(label, button.x + 10.5, y, tint);
        }
        Ok(Some(drawing))
    }
}
