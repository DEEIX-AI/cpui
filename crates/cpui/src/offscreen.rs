//! Drawing into memory without a window.

use cpui_render::{Color, FontSet, Renderer, Snapshot};

use crate::app::Error;

/// An in-memory target of `width` × `height` logical pixels at `scale`.
///
/// Draw with [`Context::frame`](crate::Context::frame), read with [`Offscreen::snapshot`].
///
/// # Examples
///
/// ```
/// use cpui::{Context, Offscreen, Theme};
///
/// # fn main() -> Result<(), cpui::Error> {
/// # struct Hello;
/// # impl cpui::App for Hello {
/// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
/// #         ui.text("Hello");
/// #     }
/// # }
/// # let mut app = Hello;
/// let mut target = Offscreen::new(200.0, 100.0, 2.0)?;
/// let mut ctx = Context::new(Theme::dark());
/// ctx.frame(&mut target, &mut app);
///
/// let snapshot = target.snapshot();
/// assert_eq!((snapshot.width, snapshot.height), (400, 200));
/// assert_eq!(snapshot.pixels.len(), 400 * 200);
/// # Ok(())
/// # }
/// ```
pub struct Offscreen {
    pub(crate) renderer: Renderer,
}

impl Offscreen {
    /// Creates a target using the platform's default fonts.
    ///
    /// # Errors
    ///
    /// Returns an error when no usable font can be found.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Offscreen;
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let target = Offscreen::new(320.0, 240.0, 2.0)?;
    /// // The size is converted to physical pixels by the scale factor.
    /// assert_eq!(target.snapshot().width, 640);
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(width: f32, height: f32, scale: f32) -> Result<Offscreen, Error> {
        let renderer = Renderer::offscreen(width, height, scale, Color::hex(0xffffff));
        renderer
            .map(|renderer| Offscreen { renderer })
            .map_err(|e| Error(e.to_string()))
    }

    /// Creates a target that keeps per-pixel alpha, for a host that composites the pixels itself,
    /// such as a texture over a game scene. It draws no window background, so what the interface
    /// leaves empty stays transparent.
    ///
    /// [`Offscreen::snapshot`] returns pixels premultiplied by their alpha in sRGB-encoded space,
    /// where CPUI blends; a host that blends in linear space converts them first. Text is drawn
    /// for the theme's background, as in a window. Canvases keep alpha, so a frame is drawn once,
    /// in the areas it changes. A frame that paints what the last one did is not drawn again: its
    /// [`damaged`](crate::FrameOutput::damaged) area is 0, and
    /// [`App::paint`](crate::App::paint) does not run.
    ///
    /// # Errors
    ///
    /// Returns an error when no usable font can be found.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Offscreen, Theme};
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # let mut app = Hello;
    /// let mut target = Offscreen::new_transparent(200.0, 100.0, 1.0)?;
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.frame(&mut target, &mut app);
    ///
    /// // The corner is empty and clear; the button is opaque.
    /// let snapshot = target.snapshot();
    /// assert_eq!(snapshot.pixels[0] >> 24, 0);
    /// assert!(snapshot.pixels.iter().any(|pixel| pixel >> 24 == 0xff));
    /// // Nothing changed, so the next frame is not drawn again.
    /// assert_eq!(ctx.frame(&mut target, &mut app).damaged, 0.0);
    /// # Ok(())
    /// # }
    /// ```
    pub fn new_transparent(width: f32, height: f32, scale: f32) -> Result<Offscreen, Error> {
        let mut target = Offscreen::new(width, height, scale)?;
        target.renderer.set_transparent(true);
        Ok(target)
    }

    /// Returns the most recently completed frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// let snapshot = target.snapshot();
    /// assert_eq!((snapshot.width, snapshot.height), (200, 100));
    /// // Each pixel is 0xAARRGGBB; the top-left corner is the white background.
    /// assert_eq!(snapshot.pixels[0] & 0x00ff_ffff, 0xffffff);
    /// # Ok(())
    /// # }
    /// ```
    pub fn snapshot(&self) -> &Snapshot {
        static EMPTY: Snapshot = Snapshot {
            pixels: Vec::new(),
            width: 0,
            height: 0,
        };
        self.renderer.snapshot().unwrap_or(&EMPTY)
    }

    /// Redraws all of the next frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// target.invalidate();
    /// let output = ctx.frame(&mut target, &mut app);
    /// assert!(output.drawn);
    /// # Ok(())
    /// # }
    /// ```
    pub fn invalidate(&mut self) {
        self.renderer.invalidate();
    }

    /// Replaces the fonts with `fonts`, dropping cached glyphs, advances, metrics and lines, and
    /// redraws the whole next frame.
    ///
    /// Works on transparent and opaque targets alike, and the target is kept: its size, scale and
    /// whether it keeps alpha stay as they are, so nothing is rebuilt.
    ///
    /// # Errors
    ///
    /// Returns an error when no usable font is found; the fonts are then kept.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSet, FontSpec, Offscreen};
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let mut target = Offscreen::new_transparent(200.0, 100.0, 1.0)?;
    /// let mut fonts = FontSet::default();
    /// fonts.mono = vec![FontSpec::Name("Menlo".into())];
    /// target.set_fonts(&fonts)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn set_fonts(&mut self, fonts: &FontSet) -> Result<(), Error> {
        self.renderer.set_fonts(fonts).map_err(|e| Error(e.to_string()))
    }

    /// Limits drawing threads: 1 disables parallel drawing, 0 (default) decides by redrawn area.
    /// Like [`Self::new`] with the given fonts, so that what is drawn does not depend on the
    /// machine's fonts.
    #[doc(hidden)]
    #[allow(clippy::missing_errors_doc)]
    pub fn with_fonts(
        width: f32,
        height: f32,
        scale: f32,
        fonts: &cpui_render::FontSet,
    ) -> Result<Offscreen, Error> {
        let background = Color::hex(0xffffff);
        let renderer = Renderer::offscreen_with(width, height, scale, background, fonts);
        renderer
            .map(|renderer| Offscreen { renderer })
            .map_err(|e| Error(e.to_string()))
    }

    /// Hints glyphs or not, whatever the platform's default (off on macOS, on elsewhere).
    #[doc(hidden)]
    #[must_use]
    pub fn with_hinting(self, hinting: bool) -> Offscreen {
        self.rebuilt(|renderer| renderer.with_hinting(hinting))
    }

    #[doc(hidden)]
    #[must_use]
    pub fn with_threads(self, threads: usize) -> Offscreen {
        self.rebuilt(|renderer| renderer.with_threads(threads))
    }

    /// Cycles through `buffers` images, like a window's buffers, to test partial redraws.
    #[doc(hidden)]
    #[must_use]
    pub fn with_buffers(self, buffers: usize) -> Offscreen {
        self.rebuilt(|renderer| renderer.with_buffers(buffers))
    }

    /// The same target drawn by `renderer`, which draws anew.
    fn rebuilt(self, renderer: impl FnOnce(Renderer) -> Renderer) -> Offscreen {
        let transparent = self.renderer.is_transparent();
        let mut renderer = renderer(self.renderer);
        renderer.set_transparent(transparent);
        Offscreen { renderer }
    }
}

#[cfg(test)]
mod tests {
    use super::Offscreen;
    use crate::{App, Context, Font, FontSet, FontSpec, FontSystem, TextAntialias, Theme, Ui};

    const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
    const MONO: &[u8] = include_bytes!("../../../assets/fonts/GeistMono-Regular.ttf");

    /// A set whose interface font is `bytes`, with the platform's fonts after it.
    fn fonts(bytes: &'static [u8]) -> FontSet {
        let mut set = FontSet::default();
        set.ui = vec![FontSpec::Bytes(bytes)];
        set
    }

    struct Card;

    impl App for Card {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(24).children(|ui| {
                let card = ui.column().p(12).rounded_md().shadow_md().bg_surface();
                card.children(|ui| {
                    ui.text("Overlay");
                });
            });
        }
    }

    struct Label;

    impl App for Label {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.text("Hello, world");
        }
    }

    #[test]
    fn set_fonts_keeps_transparency() {
        let mut target = Offscreen::new_transparent(160.0, 100.0, 2.0).unwrap();
        target.set_fonts(&fonts(INTER)).unwrap();
        Context::new(Theme::dark()).frame(&mut target, &mut Card);

        let snapshot = target.snapshot();
        assert_eq!(snapshot.pixels[0] >> 24, 0, "empty pixels are clear");
        assert!(
            snapshot.pixels.iter().any(|pixel| pixel >> 24 > 0),
            "the card is drawn"
        );
    }

    #[test]
    fn set_fonts_replaces_the_fonts() {
        let mut target = Offscreen::new_transparent(160.0, 100.0, 1.0).unwrap();
        Context::new(Theme::light()).frame(&mut target, &mut Label);
        let before = target.renderer.font_system().revision();

        let (inter, mono) = (fonts(INTER), fonts(MONO));
        target.set_fonts(&inter).unwrap();
        assert_ne!(target.renderer.font_system().revision(), before);
        assert!(
            target.renderer.is_invalidated(),
            "the next frame is redrawn"
        );
        assert!(target.renderer.is_transparent(), "alpha is kept");

        // The bundled fonts have different advances, so the measurement shows which one is used,
        // whatever the machine's fonts.
        let (text, font) = ("Hello, world", Font::ui(16.0));
        let measured = target.renderer.font_system().measure(font, text);
        assert_eq!(
            measured,
            FontSystem::new(&inter).unwrap().measure(font, text)
        );
        assert_ne!(
            measured,
            FontSystem::new(&mono).unwrap().measure(font, text)
        );
    }

    #[test]
    fn a_transparent_frame_over_the_background_is_the_opaque_frame() {
        let theme = Theme::dark();
        let mut opaque = Offscreen::new(160.0, 100.0, 2.0).unwrap();
        Context::new(theme).frame(&mut opaque, &mut Card);
        let mut target = Offscreen::new_transparent(160.0, 100.0, 2.0).unwrap();
        let mut ctx = Context::new(theme);
        ctx.frame(&mut target, &mut Card);

        let (drawn, kept) = (opaque.snapshot(), target.snapshot());
        assert_eq!(kept.pixels[0] >> 24, 0, "empty pixels are clear");
        let background = drawn.pixels[0];
        // Composited over the background; 8-bit premultiplied color is off by at most one.
        let matches = |kept: u32, drawn: u32| {
            let alpha = kept >> 24;
            [16, 8, 0].into_iter().all(|shift| {
                let [c, b, d] = [kept, background, drawn].map(|p| (p >> shift) & 0xff);
                (c + ((255 - alpha) * b + 127) / 255).abs_diff(d) <= 1
            })
        };
        assert!(kept.pixels.iter().zip(&drawn.pixels).all(|(&k, &d)| matches(k, d)));

        assert_eq!(ctx.frame(&mut target, &mut Card).damaged, 0.0);
        ctx.set_text_antialias(TextAntialias::System);
        assert!(ctx.frame(&mut target, &mut Card).damaged > 0.0);
        target.invalidate();
        assert!(ctx.frame(&mut target, &mut Card).damaged > 0.0);
    }
}
