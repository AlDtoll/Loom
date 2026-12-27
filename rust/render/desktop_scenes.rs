use super::super::super::swap;
use super::super::{Batch, DisplayList, Stage, runtime_batch, soft::panel};
use super::{Error, NativePage, Prepared, resources::DecodedPicture};
use loom_render::{
    Kind,
    drawing::Step,
    runtime::{Display, Grid},
    scene_pictures::PanelTexture,
};
use loom_render::{runtime::Snapshot, scene_pictures::ScenePictures};

#[derive(Default)]
pub(super) struct DesktopScenes {
    frames: ScenePictures,
    textures: Vec<DecodedPicture>,
    uploaded: bool,
    generation: u64,
}

impl DesktopScenes {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn refining(&self) -> bool {
        self.frames.refining()
    }

    pub fn prepare(
        &mut self,
        capture: bool,
        snapshot: &Snapshot<'_, '_>,
        pictures: &mut super::resources::NamedPictures,
        handles: &mut Vec<(u32, u32)>,
        missing: &mut Option<String>,
    ) -> Result<(), Error> {
        let scale = snapshot.display.surface().ok_or(Error::Surface)?.1.backing;
        self.frames.glyph_mask = Some(glyph_mask);
        let updated =
            self.frames
                .prepare_with_sprites(
                    snapshot,
                    scale,
                    capture,
                    |instance, backing| {
                        texture(snapshot, instance, backing, capture, missing).map(Some)
                    },
                    |name| {
                        pictures
                            .sprite(name)
                            .and_then(|(w, h, rgba)| PanelTexture::sprite(w, h, rgba).ok())
                    },
                )?;
        if !updated && self.uploaded {
            return Ok(());
        }
        self.uploaded = false;
        handles.clear();
        let images = self.frames.images();
        for (index, image) in images.iter().enumerate() {
            let [w, h] = [image.width as u32, image.height as u32];
            if let Some(texture) = self.textures.get(index) {
                texture.replace(w, h, &image.pixels)?;
            } else {
                self.textures
                    .push(DecodedPicture::rgba(w, h, &image.pixels)?);
            }
            handles.push((image.instance, self.textures[index].handle()?));
        }
        self.textures.truncate(images.len());
        self.uploaded = true;
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }
}

struct PanelStage(Stage);

impl Drop for PanelStage {
    fn drop(&mut self) {
        swap(&mut self.0);
    }
}

fn texture(
    snapshot: &Snapshot<'_, '_>,
    instance: usize,
    backing: f64,
    capture: bool,
    missing: &mut Option<String>,
) -> Result<PanelTexture, Error> {
    let grid = Grid {
        factor: 1.,
        backing,
    };
    let display = Display::panel(snapshot.layout, instance, grid).ok_or(Error::Resource)?;
    let drawing = display.drawing().ok_or(Error::Resource)?;
    if drawing.commands.iter().any(|cmd| {
        matches!(
            cmd.step,
            Step::Control {
                kind: Kind::Scene3D,
                ..
            }
        )
    }) {
        return Err(Error::Resource);
    }
    let (size, _) = display.surface().ok_or(Error::Surface)?;
    let inner = Snapshot {
        display: &display,
        ..*snapshot
    };
    let mut page = NativePage::default();
    page.prepare_resources(&inner, capture)
        .map_err(|(name, error)| {
            *missing = Some(name);
            error
        })?;
    let prepared = page.resources.scene(&inner, Prepared::default());
    let mut stage = PanelStage(Stage::default());
    swap(&mut stage.0);
    panel::loom_panel_begin(size.width as f32, size.height as f32);
    let mut batch = Batch::new(DisplayList::default(), false);
    runtime_batch::submit(prepared.frame(), &mut batch, None)?;
    let (width, height, pixels) = panel::finish_texture(backing as f32).ok_or(Error::Resource)?;
    PanelTexture::new(width, height, pixels).map_err(|_| Error::Resource)
}

fn glyph_mask(c: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    use crate::desktop::{glass, text};
    if !(2..=256).contains(&width)
        || !(2..=256).contains(&height)
        || c.len_utf16() != 1
        || c.is_control()
    {
        return None;
    }
    if c == ' ' {
        return Some(vec![0; width * height]);
    }
    if c.is_whitespace()
        || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
    {
        return None;
    }
    let mut face = super::resources::Face {
        family: super::desktop_text::monospaced(),
        size: 10.,
        weight: if bold { 600. } else { 500. },
        flags: 0,
        color: u32::MAX,
    };
    let probe = text::batch::metrics(face);
    let clusters = text::batch::shape("M", face, 0.);
    if probe.ascent <= 0. || clusters.len() != 1 {
        return None;
    }
    let advance = (clusters[0].advance / 10.).max(0.4);
    let line = ((probe.ascent + probe.descent) / 10.).max(0.8);
    face.size = (width as f32 / advance).min(height as f32 / line).max(1.);
    let metrics = text::batch::metrics(face);
    let baseline =
        height as f32 - ((height as f32 - metrics.ascent + metrics.descent) / 2.).round();
    let mut buf = [0; 4];
    let made = glass::label_mask(
        c.encode_utf8(&mut buf),
        face.family,
        face.size,
        face.weight,
        0,
        1.,
        [0., baseline],
        true,
    );
    let (w, h) = (made.width as usize, made.height as usize);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) || !(0.0..=512.).contains(&made.advance) {
        return None;
    }
    let x = made.x as i64 + ((width as f32 - made.advance) / 2.).round() as i64;
    let y = made.y as i64;
    let (left, right) = (x.max(0), (x + w as i64).min(width as i64));
    let (top, bottom) = (y.max(0), (y + h as i64).min(height as i64));
    if left >= right || top >= bottom {
        return None;
    }
    let mut pixels = vec![0; w * h];
    if !glass::loom_label_mask_read(pixels.as_mut_slice().into()) {
        return None;
    }
    let mut cell = vec![0; width * height];
    let n = (right - left) as usize;
    for row in top..bottom {
        let start = (row - y) as usize * w + (left - x) as usize;
        let to = row as usize * width + left as usize;
        cell[to..to + n].copy_from_slice(&pixels[start..start + n]);
    }
    Some(cell)
}
