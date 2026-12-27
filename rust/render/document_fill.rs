use super::{Batch, Canvas, DisplayList, Draw, Error, Painter, Picture, Shell, list, shape};

impl Painter<'_> {
    pub(super) fn document_fill(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        instance: u32,
        shell: Shell,
    ) -> Result<(), Error> {
        let Some(handle) = self.frame.resources.scene_picture(instance) else {
            return Ok(());
        };
        let picture = Picture {
            handle,
            time: 0.,
            shape: shape(shell),
            image: shell.frame,
            tint: None,
            opacity: canvas.alpha as f32,
            grows: 0.,
        };
        list(
            batch,
            canvas,
            DisplayList {
                commands: &[Draw::Picture(0)],
                pictures: &[picture],
                ..Default::default()
            },
            1.,
        )
    }
}
