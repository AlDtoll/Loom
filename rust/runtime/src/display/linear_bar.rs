use super::{Effect, Grid, Ink, Paint, Shell, Theme, effects::Fields, scene::Pen, slider::put};
use crate::{
    layout::{box_model::Insets, page::input, style::COORDINATE},
    model::{Frame, Value},
    values::{Result, Values},
};
use loom_motion::{Align, LinearGeometry, LinearOptions, Range, Rect};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bar {
    options: LinearOptions,
    fetching: Ink,
    preview: Ink,
}

impl Bar {
    pub fn read(values: Values<'_>, record: Value, theme: &mut Theme) -> Result<Self> {
        let fields = Fields { values, record };
        let color =
            |name, theme: &mut Theme| fields.ink(fields.find(name)?.unwrap_or(Value::Null), theme);
        let mut options = LinearOptions {
            align: match fields.input("align")?.text() {
                Some("center") => Align::Center,
                Some("top") => Align::Top,
                _ => Align::Bottom,
            },
            round: fields.input("round")?.truthy(),
            radius: fields.input("radius")?.double(),
            minimum: fields.input("minimum")?.truthy(),
            fetching: fields.input("fetching")?.double().unwrap_or(0.),
            preview: fields.input("preview")?.double(),
            ..Default::default()
        };
        let coordinate = |v| -> Result<Option<f64>> {
            Ok(input(values, v)?
                .double()
                .filter(|v| !v.is_nan())
                .map(|v| v.clamp(-COORDINATE, COORDINATE)))
        };
        for item in fields.list("ranges")?.unwrap_or_default() {
            if let Value::List(pair) = item
                && let &[a, b] = values.list(*pair)?
                && let (Some(start), Some(end)) = (coordinate(a)?, coordinate(b)?)
                && start <= end
            {
                options.ranges.push(Range { start, end });
            }
        }
        Ok(Self {
            options,
            fetching: color("fetchingColor", theme)?,
            preview: color("previewColor", theme)?,
        })
    }

    pub fn draw(
        &self,
        frame: Frame,
        padding: Insets,
        height: f64,
        fraction: f64,
        grid: Grid,
        paint: &Paint,
        theme: &Theme,
        pen: &mut Pen<'_>,
    ) {
        let scale = grid.backing.max(1.);
        let geometry = LinearGeometry {
            height,
            options: self.options.clone(),
            insets: loom_motion::Insets {
                leading: padding.leading,
                trailing: padding.trailing,
                ..Default::default()
            },
        };
        let parts = geometry.parts(
            fraction,
            &Rect::new(0., 0., frame.width, frame.height),
            scale,
            None,
        );
        let track = parts.container;
        let shell = |x: f64, y: f64, rect: Rect, radius: f64| Shell {
            frame: Frame {
                x: x + rect.origin.x,
                y: y + rect.origin.y,
                width: rect.size.width,
                height: rect.size.height,
            },
            radii: [radius.max(0.).min(rect.width().min(rect.height()) / 2.); 4],
            smooth: false,
        };
        if track.size.width <= 0. || track.size.height <= 0. {
            return;
        }
        let radius = geometry.radius();
        let clip = shell(frame.x, frame.y, track, radius);
        let level = pen.level();
        pen.open(Effect::Clip(clip));
        if let Some(ink) = paint.background.shown() {
            put(pen, clip, theme.rgba(ink));
        }
        let fill = |rect, radius| shell(clip.frame.x, clip.frame.y, rect, radius);
        let loaded = theme.color(self.fetching, "disabledTrack");
        put(pen, fill(parts.fetching, radius), loaded);
        for range in geometry.visible_ranges(fraction) {
            put(
                pen,
                fill(geometry.range_frame(range, &track, scale), radius),
                loaded,
            );
        }
        if let Some(preview) = parts.preview
            && let Some(ink) = self.preview.shown()
        {
            put(pen, fill(preview, 0.), theme.rgba(ink));
        }
        put(
            pen,
            fill(parts.progress, geometry.progress_radius()),
            theme.color(paint.tint, "accent"),
        );
        pen.close(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, session::Input, values::Arena};

    #[test]
    fn linear_tracks_preserve_valid_buffered_intervals_and_preview_ink() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let ranges = [
            Input::List(&[Input::Double(0.2), Input::Double(0.7)]),
            Input::List(&[Input::Double(0.7), Input::Double(0.1)]),
            Input::List(&[Input::Int(0)]),
            Input::List(&[Input::Null, Input::Int(1)]),
        ];
        let record = Input::Record(&[
            ("align", Input::Text("center")),
            ("round", Input::Bool(true)),
            ("radius", Input::Int(0)),
            ("preview", Input::Double(0.6)),
            ("previewColor", Input::Text("#ff0000")),
            ("ranges", Input::List(&ranges)),
        ])
        .value(&constants, &mut arena)
        .unwrap();
        let mut theme = Theme::standard(false);
        let bar = Bar::read(
            Values {
                constants: &constants,
                arena: &arena,
            },
            record,
            &mut theme,
        )
        .unwrap();
        assert_eq!(bar.options.align, Align::Center);
        assert!(bar.options.round);
        assert_eq!(bar.options.radius, Some(0.));
        assert_eq!(
            bar.options.ranges,
            [Range {
                start: 0.2,
                end: 0.7
            }]
        );
        assert_eq!(bar.options.preview, Some(0.6));
        assert_eq!(theme.rgba(bar.preview), [1., 0., 0., 1.]);
    }
}
