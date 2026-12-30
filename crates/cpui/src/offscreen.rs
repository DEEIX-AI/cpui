//! Drawing into memory without a window.

use cpui_render::{Color, FontSet, Renderer, Snapshot};

use crate::app::Error;

/// An in-memory target sized in logical or physical pixels at a display scale.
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

    /// Creates a target with the host's physical pixel dimensions and the default fonts.
    ///
    /// Pass a window or texture size directly. The scale sets the logical viewport size.
    /// A nonpositive or nonfinite scale uses 1. Sizes too large to represent give an empty image.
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
    /// let target = Offscreen::new_physical(901, 600, 1.75)?.transparent(true);
    /// let image = target.snapshot();
    /// assert_eq!((image.width, image.height), (901, 600));
    /// # Ok(())
    /// # }
    /// ```
    pub fn new_physical(width_px: u32, height_px: u32, scale: f32) -> Result<Offscreen, Error> {
        Renderer::offscreen_physical(width_px, height_px, scale, Color::hex(0xffffff))
            .map(|renderer| Offscreen { renderer })
            .map_err(|e| Error(e.to_string()))
    }

    /// Like [`Self::new`], drawing with `fonts`, as the app's own embedded with
    /// [`FontSpec::Bytes`](crate::FontSpec::Bytes); the platform's serve the characters they lack.
    /// A browser has no fonts of its own, so a target there is created this way. To change the
    /// fonts later, replace the target: the interface's state stays in its
    /// [`Context`](crate::Context).
    ///
    /// # Errors
    ///
    /// Returns an error when no usable font can be found.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSet, FontSpec, Offscreen};
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let mut fonts = FontSet::default();
    /// fonts.ui = vec![FontSpec::Name("Georgia".into())];
    /// let target = Offscreen::with_fonts(320.0, 240.0, 2.0, &fonts)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_fonts(
        width: f32,
        height: f32,
        scale: f32,
        fonts: &FontSet,
    ) -> Result<Offscreen, Error> {
        let background = Color::hex(0xffffff);
        let renderer = Renderer::offscreen_with(width, height, scale, background, fonts);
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
        Offscreen::new(width, height, scale).map(|target| target.transparent(true))
    }

    /// Sets whether the target keeps per-pixel alpha, as one from [`Self::new_transparent`] does.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSet, Offscreen};
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let fonts = FontSet::default();
    /// let target = Offscreen::with_fonts(320.0, 240.0, 1.0, &fonts)?.transparent(true);
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn transparent(mut self, transparent: bool) -> Offscreen {
        self.renderer.set_transparent(transparent);
        self
    }

    /// Resizes the target in logical pixels at the given display scale, keeping its fonts,
    /// glyph cache and transparency.
    ///
    /// A change in physical size gives a blank snapshot. A change in size or scale redraws
    /// the whole next frame. Nonpositive dimensions give an empty image. A nonpositive or
    /// nonfinite scale uses 1.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Offscreen;
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let mut target = Offscreen::new_transparent(200.0, 100.0, 1.0)?;
    /// target.resize(320.0, 180.0, 1.5);
    /// let image = target.snapshot();
    /// assert_eq!((image.width, image.height), (480, 270));
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize(&mut self, width: f32, height: f32, scale: f32) {
        self.renderer.resize_offscreen(width, height, scale);
    }

    /// Resizes the target like [`Self::resize`], taking the width and height in physical pixels.
    ///
    /// As with [`Self::new_physical`], sizes too large to represent give an empty image.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Offscreen;
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let mut target = Offscreen::new_physical(901, 600, 1.75)?;
    /// target.resize_physical(915, 908, 1.75);
    /// let image = target.snapshot();
    /// assert_eq!((image.width, image.height), (915, 908));
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize_physical(&mut self, width_px: u32, height_px: u32, scale: f32) {
        self.renderer.resize_offscreen_physical(width_px, height_px, scale);
    }

    /// Returns the most recently completed frame, or a blank image after a change in pixel size.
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

    /// Hints glyphs or not, whatever the platform's default (off on macOS, on elsewhere).
    #[doc(hidden)]
    #[must_use]
    pub fn with_hinting(self, hinting: bool) -> Offscreen {
        self.rebuilt(|renderer| renderer.with_hinting(hinting))
    }

    /// Limits drawing threads: 1 disables parallel drawing, 0 (default) decides by redrawn area.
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
    use crate::{App, Context, TextAntialias, Theme, Ui};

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

    #[test]
    fn a_context_draws_a_new_target_as_it_drew_the_first() {
        let mut ctx = Context::new(Theme::dark());
        let mut draw = || {
            let mut target = Offscreen::new(160.0, 100.0, 1.0).unwrap();
            ctx.frame(&mut target, &mut Card);
            target.snapshot().pixels.clone()
        };
        let first = draw();
        assert_eq!(draw(), first);
    }

    #[test]
    fn physical_targets_keep_odd_and_even_pixel_sizes_at_fractional_scales() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let mut target = Offscreen::new_physical(901, 600, scale).unwrap().transparent(true);
            let mut ctx = Context::new(Theme::dark());
            let sizes = [(901, 600), (908, 915), (915, 908)];
            for (i, (width, height)) in sizes.into_iter().enumerate() {
                if i > 0 {
                    target.resize_physical(width, height, scale);
                }
                let size = (width, height);
                assert_eq!((target.snapshot().width, target.snapshot().height), size);
                let output = ctx.frame(&mut target, &mut Card);
                let [rect] = output.damaged_rects() else {
                    panic!("expected one full upload");
                };
                assert_eq!(
                    (rect.x, rect.y, rect.width, rect.height),
                    (0, 0, width, height)
                );
                let image = target.snapshot();
                assert_eq!((image.width, image.height), size);
                assert_eq!(image.pixels.len(), (width * height) as usize);
                assert_eq!(image.pixels[0], 0);
                assert!(image.pixels.iter().any(|&p| p >> 24 != 0));
                target.resize_physical(width, height, scale);
                assert!(ctx.frame(&mut target, &mut Card).damaged_rects().is_empty());
            }
        }
    }

    #[test]
    fn the_last_physical_pixel_can_be_painted_and_hit_at_zoom() {
        use crate::{Color, Rect, Sizing};

        struct Panel(bool);
        impl App for Panel {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let response = ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                    let (w, h) = p.size();
                    p.rect(Rect::new(0.0, 0.0, w, h), Color::hex(0x2165b2));
                });
                self.0 = response.hovered();
            }
        }
        let mut target = Offscreen::new_physical(901, 62, 1.75).unwrap().transparent(true);
        let mut ctx = Context::new(Theme::dark());
        let mut panel = Panel(false);
        ctx.set_zoom(1.5);
        let scale = 1.75 * 1.5;
        ctx.input.pointer = Some((900.5 / scale, 61.5 / scale));
        ctx.frame(&mut target, &mut panel);
        assert!(panel.0);
        assert_eq!(target.snapshot().pixels.last(), Some(&0xff21_65b2));
        ctx.input.pointer = Some((901.0 / scale, 61.5 / scale));
        ctx.frame(&mut target, &mut panel);
        assert!(!panel.0);
    }

    #[test]
    fn physical_sizes_do_not_pass_through_floats_even_for_empty_images() {
        let width = (1 << 24) + 1;
        let mut target = Offscreen::new_physical(width, 0, 1.75).unwrap();
        assert_eq!(target.snapshot().width, width);
        target.resize_physical(0, width, 1.75);
        assert_eq!(target.snapshot().height, width);
        assert!(target.snapshot().pixels.is_empty());
    }

    #[test]
    fn resizing_redraws_the_whole_overlay_once() {
        let mut target = Offscreen::new_transparent(160.0, 100.0, 1.0).unwrap().with_buffers(3);
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut Card);
        for (width, height, scale) in [
            (200.0, 120.0, 1.0),
            (160.0, 96.0, 1.25), // Same physical size, different layout.
            (170.0, 105.0, 1.75),
            (160.0, 100.0, 1.0),
        ] {
            let mut fresh = Offscreen::new_transparent(width, height, scale).unwrap();
            Context::new(Theme::dark()).frame(&mut fresh, &mut Card);
            let expected = fresh.snapshot();
            target.resize(width, height, scale);
            assert_eq!(target.snapshot().width, expected.width);
            assert_eq!(target.snapshot().height, expected.height);
            let output = ctx.frame(&mut target, &mut Card);
            let [whole] = output.damaged_rects() else {
                panic!("a resize needs one full upload");
            };
            assert_eq!((whole.x, whole.y), (0, 0));
            assert_eq!(
                (whole.width, whole.height),
                (expected.width, expected.height)
            );
            assert!(target.snapshot().pixels == expected.pixels);
            target.resize(width, height, scale);
            assert!(ctx.frame(&mut target, &mut Card).damaged_rects().is_empty());
        }
    }

    #[test]
    fn an_empty_target_can_be_resized_again() {
        let mut target = Offscreen::new(160.0, 100.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut Card);
        for (w, h, scale) in [(0.0, 40.0, 0.0), (50.0, -1.0, -2.0)] {
            target.resize(w, h, scale);
            assert!(target.snapshot().pixels.is_empty());
            assert!(ctx.frame(&mut target, &mut Card).damaged_rects().is_empty());
        }
        target.resize(160.0, 100.0, 2.0);
        let output = ctx.frame(&mut target, &mut Card);
        assert_eq!(output.damaged_rects()[0].width, 320);
        assert_eq!(target.snapshot().pixels.len(), 320 * 200);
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
