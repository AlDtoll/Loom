use crate::{Frame, TableRange, list::Error};
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub bytes: TableRange,
    pub image: Option<u32>,
    pub height: Option<f64>,
    pub emoji: bool,
    pub tint: Option<u32>,
    pub shown: f64,
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            bytes: TableRange::default(),
            image: None,
            height: None,
            emoji: false,
            tint: None,
            shown: 1.,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fragment {
    pub image: u32,
    pub line: usize,
    pub bytes: Range<u32>,
    pub end: u32,
}

pub fn image_fragments(
    marks: &[Mark],
    concealed: bool,
    lines: usize,
    mut bounds: impl FnMut(usize) -> Range<u32>,
    mut visit: impl FnMut(Fragment, &Mark) -> Result<(), Error>,
) -> Result<(), Error> {
    if marks.len() > crate::list::MAX_COMMANDS || lines > crate::list::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    let mut line = 0;
    let mut cached = None;
    for mark in marks {
        let Some(image) = mark.image else {
            continue;
        };
        if mark.bytes.count == 0 || !concealed && mark.shown <= 0. {
            continue;
        }
        if !mark.shown.is_finite() || mark.height.is_some_and(|h| !h.is_finite() || h < 0.) {
            return Err(Error::Geometry);
        }
        let start = mark.bytes.start;
        let end = start.checked_add(mark.bytes.count).ok_or(Error::Index)?;
        while line < lines {
            let r = cached.get_or_insert_with(|| bounds(line));
            if r.start >= end {
                break;
            }
            let bytes = start.max(r.start)..end.min(r.end);
            if !bytes.is_empty() {
                visit(
                    Fragment {
                        image,
                        line,
                        bytes,
                        end: r.end,
                    },
                    mark,
                )?;
                break;
            }
            line += 1;
            cached = None;
        }
        if line == lines {
            break;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Band {
    pub origin: [f64; 2],
    pub ascent: f64,
    pub descent: f64,
}

impl Band {
    pub fn picture(
        self,
        mark: &Mark,
        left: f64,
        right: f64,
        font_height: f64,
    ) -> Result<Frame, Error> {
        let width = right.ceil() - left.floor();
        let frame = Frame {
            x: left.floor() - 1. + self.origin[0].floor(),
            y: (-self.ascent).floor() - 2. + self.origin[1],
            width: width + width % 2. + 4.,
            height: (self.ascent + self.descent).ceil() + 4.,
        };
        let frame = if mark.emoji {
            frame
        } else {
            let width = right - left;
            let height = mark.height.unwrap_or_else(|| width.min(font_height * 1.25));
            Frame {
                x: frame.x + frame.width / 2. - width / 2.,
                y: frame.y + frame.height / 2. - height / 2. + 1.,
                width,
                height,
            }
        };
        crate::list::frame_ok(frame)
            .then_some(frame)
            .ok_or(Error::Geometry)
    }
}
