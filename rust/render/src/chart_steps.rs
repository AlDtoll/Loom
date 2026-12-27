use super::{Error, Frame, Label, MAX_COMMANDS, Snapshot, StepFills, packed};
use crate::{
    TableRange,
    geometry::Affine,
    list::{Command, Layer, Path, PathStyle},
};
use loom_runtime::display::ChartSource;

impl StepFills {
    fn chart_line(
        &mut self,
        area: Frame,
        points: impl ExactSizeIterator<Item = (f64, f64)>,
        color: u32,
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
                width: 2.,
                miter: 10.,
                cap: 0,
                join: 0,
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
            .step_chart(frame, scale, theme.dark)
            .map_err(|_| Error::Index)?
        else {
            return Ok(None);
        };
        let mut drawing = Self::default();
        let area = chart.plot;
        let secondary = packed(theme.token("secondary"), 1.);
        let fallback = [
            0x3497edff, 0xf34c44ff, 0x4bd964ff, 0xfac737ff, 0xaf52deff, 0xff9500ff, 0x30b0c7ff,
            0xff2d55ff,
        ];
        let colors: Vec<_> = chart
            .colors
            .iter()
            .enumerate()
            .map(|(i, s)| {
                theme
                    .resolve_color(s)
                    .map_or(fallback[i % 8], |color| packed(color, 1.))
            })
            .collect();
        if chart.strokes.len() + chart.vertical.len() * 2 + chart.horizontal.len() + 2
            > MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        for (index, points) in chart.strokes {
            if let Some(&color) = colors.get(index) {
                drawing.chart_line(area, points.iter().map(|p| (p.x, p.y)), color)?;
            }
        }
        drawing.chart_clip(Layer::Clip(Frame {
            x: area.x - 16.,
            y: area.y - 1.,
            width: area.width + 32.,
            height: area.height + 2.,
        }));
        let (grid, baseline) = if !chart.dual_axis {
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
        Ok(Some(drawing))
    }
}
