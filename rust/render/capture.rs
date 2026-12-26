use super::{Damage, Error, Input, Presenter, Revision, Surface, media, text};
use gpui::{
    AnyWindowHandle, AppContext, Context, IntoElement, Render, Styled, TestAppContext, Window,
    canvas, px, size,
};
use std::{cell::RefCell, rc::Rc};

struct Page(Rc<RefCell<Presenter>>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let presenter = self.0.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, app| presenter.borrow_mut().paint(window, app),
        )
        .size_full()
    }
}

pub struct Capture {
    context: TestAppContext,
    handle: AnyWindowHandle,
    presenter: Rc<RefCell<Presenter>>,
    surface: Surface,
}

impl Capture {
    pub fn open(width: f32, height: f32, scale: f32) -> Result<Self, Error> {
        let surface = Surface {
            width,
            height,
            scale,
            effects: false,
        };
        surface.validate()?;
        let fonts = gpui_platform::current_text_system();
        text::install_platform(fonts.clone());
        let mut context = TestAppContext::builder()
            .with_text_system(fonts)
            .with_renderer_factory(gpui_platform::current_headless_renderer)
            .build();
        context.update(crate::desktop::window::load_fonts);
        let presenter = Rc::new(RefCell::new(Presenter::default()));
        let scene = presenter.clone();
        let handle = context
            .open_headless_window(size(px(width), px(height)), move |_, app| {
                app.new(|_| Page(scene))
            })
            .map_err(|_| Error::Surface)?
            .into();
        context
            .platform()
            .window(handle)
            .ok_or(Error::Surface)?
            .simulate_scale_factor_change(scale);
        context
            .update_window(handle, |_, window, _| {
                text::install(window.text_system().clone())
            })
            .map_err(|_| Error::Surface)?;
        Ok(Self {
            context,
            handle,
            presenter,
            surface,
        })
    }

    pub fn render<'a>(
        &mut self,
        revision: Revision,
        input: impl Into<Input<'a>>,
    ) -> Result<Option<image::RgbaImage>, Error> {
        if self.presenter.borrow().last == Some((self.surface, revision)) {
            return Ok(None);
        }
        let damage = self
            .context
            .update_window(self.handle, |_, window, app| {
                text::install(window.text_system().clone());
                media::sweep(app, window);
                let damage = self
                    .presenter
                    .borrow_mut()
                    .update(self.surface, revision, input);
                media::read_asked();
                damage
            })
            .map_err(|_| Error::Surface)??;
        if damage == Damage::None {
            return Ok(None);
        }
        self.expose().map(Some)
    }

    pub fn expose(&mut self) -> Result<image::RgbaImage, Error> {
        let image = self
            .context
            .update_window(self.handle, |_, window, app| {
                text::install(window.text_system().clone());
                window.refresh();
                window.draw(app).clear(app);
                window.render_to_image()
            })
            .map_err(|_| Error::Surface)?
            .map_err(|_| Error::Surface)?;
        let extent = image.size();
        let mut bytes = image.into_bytes();
        for p in bytes.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        image::RgbaImage::from_raw(extent.width.0 as u32, extent.height.0 as u32, bytes)
            .ok_or(Error::Surface)
    }
}
