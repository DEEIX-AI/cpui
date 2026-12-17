//! Dragging text or files out of the window to another program.

use std::path::PathBuf;

/// What a drag out of the window carries to the program it is dropped on: text, files or both.
///
/// Give it to [`Ui::drag_out`](crate::Ui::drag_out).
///
/// # Examples
///
/// ```
/// use cpui::DragOut;
///
/// let text = DragOut::text("https://example.com");
/// let files = DragOut::files(["/tmp/a.txt", "/tmp/b.txt"]);
/// assert_eq!(text.label(), "https://example.com");
/// assert_eq!(files.label(), "2 files");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DragOut {
    pub(crate) text: Option<String>,
    pub(crate) files: Vec<PathBuf>,
}

impl DragOut {
    /// A drag of text, such as a selection or a link.
    pub fn text(text: impl Into<String>) -> DragOut {
        DragOut {
            text: Some(text.into()),
            files: Vec::new(),
        }
    }

    /// A drag of files, by their paths.
    pub fn files<P: Into<PathBuf>>(paths: impl IntoIterator<Item = P>) -> DragOut {
        DragOut {
            text: None,
            files: paths.into_iter().map(Into::into).collect(),
        }
    }

    /// The text dragged.
    pub fn as_text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The files dragged.
    pub fn as_files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Whether the drag carries nothing, which no program could take.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.text.as_deref().is_none_or(str::is_empty)
    }

    /// A line that says what is dragged, shown beside the pointer: the name of the file, how many
    /// files, or the first line of the text.
    pub fn label(&self) -> String {
        match (self.files.as_slice(), &self.text) {
            ([file], _) => file.file_name().map_or_else(
                || file.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            ([], Some(text)) => text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or_default()
                .to_owned(),
            (files, _) => format!("{} files", files.len()),
        }
    }
}

/// How a drag out of the window ended, from [`Ui::drag_out`](crate::Ui::drag_out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DragEnd {
    /// A program took a copy of what was dragged.
    Dropped,
    /// It was released where nothing takes it, or cancelled.
    Cancelled,
}

/// A small picture shown beside the pointer while a drag out of the window is on.
///
/// A hosted interface draws it and passes it to the host, which shows it during
/// [`Ui::host_drag_out`](crate::Ui::host_drag_out). The pixels are non-premultiplied RGBA when
/// created with [`DragImage::from_rgba`] or read with [`DragImage::rgba`].
///
/// # Examples
///
/// ```
/// let image = cpui::DragImage::from_rgba(2, 1, 1.0, vec![255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
/// assert_eq!((image.width(), image.height()), (2, 1));
/// assert_eq!(image.rgba(), vec![255, 0, 0, 255, 0, 0, 255, 128]);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DragImage {
    /// Physical pixels.
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The scale of the window it was drawn for.
    #[cfg_attr(
        windows,
        allow(dead_code, reason = "Windows takes the size in physical pixels")
    )]
    pub(crate) scale: f32,
    /// Row by row, premultiplied by alpha, as `0xAARRGGBB`.
    pub(crate) pixels: Vec<u32>,
}

/// The widest the picture is, in logical pixels.
const IMAGE_MAX_WIDTH: f32 = 260.0;

impl DragImage {
    /// Draws `label` as a picture to show beside the pointer, with the app's `theme` and `fonts`,
    /// at the window's `scale` and the app's `zoom`. `None` if nothing could be drawn: the drag
    /// goes on without it.
    ///
    /// # Examples
    ///
    /// ```
    /// let theme = cpui::Theme::light();
    /// let fonts = cpui::FontSet::default();
    /// let image = cpui::DragImage::from_label("notes.txt", &theme, &fonts, 1.0, 1.0);
    /// assert!(image.is_some_and(|image| image.width() > 0 && image.height() > 0));
    /// ```
    pub fn from_label(
        label: &str,
        theme: &crate::Theme,
        fonts: &crate::FontSet,
        scale: f32,
        zoom: f32,
    ) -> Option<DragImage> {
        drag_image(label, *theme, fonts, scale, zoom)
    }

    /// Creates a picture from `width` × `height` non-premultiplied RGBA pixels at `scale`.
    ///
    /// Returns `None` when `rgba` does not hold exactly `width * height * 4` bytes or the size is
    /// empty. A non-finite or non-positive scale becomes 1.
    ///
    /// # Examples
    ///
    /// ```
    /// let nonempty = vec![255, 255, 255, 255];
    /// let image = cpui::DragImage::from_rgba(1, 1, 2.0, nonempty).unwrap();
    /// assert_eq!(image.scale(), 2.0);
    /// assert!(cpui::DragImage::from_rgba(1, 1, 1.0, vec![0, 0, 0]).is_none());
    /// ```
    pub fn from_rgba(width: u32, height: u32, scale: f32, rgba: Vec<u8>) -> Option<DragImage> {
        let count = (width as usize).checked_mul(height as usize)?;
        if count == 0 || rgba.len() != count.checked_mul(4)? {
            return None;
        }
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| {
                let (red, green, blue, alpha) = (
                    u32::from(pixel[0]),
                    u32::from(pixel[1]),
                    u32::from(pixel[2]),
                    u32::from(pixel[3]),
                );
                let premultiply = |channel: u32| (channel * alpha + 127) / 255;
                (alpha << 24)
                    | (premultiply(red) << 16)
                    | (premultiply(green) << 8)
                    | premultiply(blue)
            })
            .collect();
        Some(DragImage {
            width,
            height,
            scale,
            pixels,
        })
    }

    /// Width in physical pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in physical pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The scale of the window the picture was drawn for.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The picture as non-premultiplied RGBA pixels, row by row from the top.
    ///
    /// # Examples
    ///
    /// ```
    /// let image = cpui::DragImage::from_rgba(1, 1, 1.0, vec![10, 20, 30, 255]).unwrap();
    /// assert_eq!(image.rgba(), vec![10, 20, 30, 255]);
    /// assert_eq!(image.rgba().len(), (image.width() * image.height() * 4) as usize);
    /// ```
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for &pixel in &self.pixels {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            let unpremultiply = |channel: u8| {
                if alpha == 0 {
                    0
                } else if alpha == 255 {
                    channel
                } else {
                    ((u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255)
                        as u8
                }
            };
            out.extend_from_slice(&[
                unpremultiply(red),
                unpremultiply(green),
                unpremultiply(blue),
                alpha,
            ]);
        }
        out
    }

    /// The size in logical pixels of the window the picture was drawn for.
    #[cfg(target_os = "macos")]
    pub(crate) fn logical_size(&self) -> (f64, f64) {
        let scale = f64::from(self.scale);
        (
            f64::from(self.width) / scale,
            f64::from(self.height) / scale,
        )
    }
}

/// What draws the picture: a panel, as a popover is, holding the label.
struct Chip {
    label: String,
    rect: crate::Rect,
}

impl crate::App for Chip {
    fn ui(&mut self, ui: &mut crate::Ui<'_>) {
        let theme = ui.theme();
        let style = crate::Style::row()
            .px(theme.spacing * 1.5)
            .py(theme.spacing)
            .max_w(IMAGE_MAX_WIDTH)
            .bg(theme.surface)
            .border(1, theme.border)
            .rounded(theme.radius_lg);
        let ((), chip) = ui.container(style).children_with_response(|ui| {
            ui.text(&self.label).truncate();
        });
        self.rect = chip.rect();
    }
}

/// Draws `label` as a picture to show beside the pointer, with the app's theme and fonts, at the
/// window's `scale` and the app's `zoom`. `None` if nothing could be drawn: the drag goes on without it.
pub(crate) fn drag_image(
    label: &str,
    theme: crate::Theme,
    fonts: &crate::FontSet,
    scale: f32,
    zoom: f32,
) -> Option<DragImage> {
    use crate::{Context, Offscreen};
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let drawn_at = scale * zoom;
    let mut target = Offscreen::with_fonts(IMAGE_MAX_WIDTH + 8.0, 64.0, drawn_at, fonts)
        .ok()?
        .transparent(true);
    let mut ctx = Context::new(theme);
    let mut chip = Chip {
        label: label.to_owned(),
        rect: crate::Rect::default(),
    };
    // The first frame places the panel, the second draws it where it is.
    ctx.frame(&mut target, &mut chip);
    ctx.frame(&mut target, &mut chip);
    let snapshot = target.snapshot();
    let width = ((chip.rect.right() * drawn_at).ceil() as u32).min(snapshot.width);
    let height = ((chip.rect.bottom() * drawn_at).ceil() as u32).min(snapshot.height);
    if width == 0 || height == 0 {
        return None;
    }
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        let row = (y * snapshot.width) as usize;
        pixels.extend_from_slice(&snapshot.pixels[row..row + width as usize]);
    }
    Some(DragImage {
        width,
        height,
        scale,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(windows, target_os = "macos"))]
    use crate::{FontSet, Theme};

    #[test]
    fn host_drag_out_keeps_the_supplied_picture() {
        struct HostDrag;
        impl crate::App for HostDrag {
            fn ui(&mut self, ui: &mut crate::Ui<'_>) {
                let image = DragImage::from_rgba(1, 1, 1.0, vec![1, 2, 3, 255]);
                ui.host_drag_out(DragOut::text("drag"), image);
            }
        }
        let mut ctx = crate::Context::new(Theme::light());
        let mut target = crate::Offscreen::new(100.0, 80.0, 1.0).expect("target");
        let output = ctx.frame(&mut target, &mut HostDrag);
        assert!(output.drag_out.is_some());
        let image = ctx.host_drag_image.as_ref().expect("picture kept");
        assert_eq!((image.width(), image.height()), (1, 1));
        assert_eq!(image.rgba(), vec![1, 2, 3, 255]);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_picture_is_a_panel_that_fits_its_label_up_to_a_limit() {
        let draw = |label: &str| drag_image(label, Theme::light(), &FontSet::default(), 2.0, 1.0);
        let (short, long) = (
            draw("a.txt").expect("drawn"),
            draw(&"w".repeat(200)).expect("drawn"),
        );
        assert!(short.width < long.width, "a longer label is wider");
        assert!(
            long.width as f32 <= IMAGE_MAX_WIDTH * 2.0,
            "up to the limit"
        );
        assert_eq!(short.pixels.len(), (short.width * short.height) as usize);
        // Rounded corners are clear and the panel is opaque inside.
        assert_eq!(short.pixels[0] >> 24, 0);
        let middle = short.pixels[(short.height / 2 * short.width) as usize + 2];
        assert_eq!(middle >> 24, 0xff);
    }
}
