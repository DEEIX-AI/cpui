//! `Bitmap::from_svg`, `Bitmap::from_svg_tinted` and `Svg` rasterize built-in SVG images.

use cpui::{App, Bitmap, Color, Context, Offscreen, Svg, Theme, Ui};

const LOGO: &[u8] = include_bytes!("../../../../docs/images/logo.svg");
const LOGO_DARK: &[u8] = include_bytes!("../../../../docs/images/logo-dark.svg");

#[test]
fn svg_logo_and_tinted_icon_render_into_ui_image() {
    let parsed = Svg::parse(LOGO).unwrap();
    assert_eq!(parsed.size(), (64.0, 64.0));
    let logo = Bitmap::from_svg(LOGO, 64, 64).unwrap();
    let logo_dark = Bitmap::from_svg(LOGO_DARK, 64, 64).unwrap();
    assert_eq!(logo.size(), (64, 64));
    assert_ne!(logo, logo_dark);

    // A `currentColor` line icon in the exact shape emitted by `cpui-icons`.
    let icon_svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>"#;
    let red_icon = Bitmap::from_svg_tinted(icon_svg, 48, 48, Color::hex(0xdc2626)).unwrap();
    let blue_icon = Bitmap::from_svg_tinted(icon_svg, 48, 48, Color::hex(0x2563eb)).unwrap();
    assert_ne!(red_icon, blue_icon);

    struct Gallery {
        logo: Bitmap,
        icon: Bitmap,
    }
    impl App for Gallery {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().gap(8).children(|ui| {
                ui.image(&self.logo).size(64, 64);
                ui.image(&self.icon).size(48, 48);
            });
        }
    }

    let mut target = Offscreen::new(160.0, 80.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Gallery {
        logo,
        icon: red_icon,
    };
    let first = ctx.frame(&mut target, &mut app);
    assert!(first.damaged > 0.0);
    // Steady frame with unchanged SVG bitmaps does not redraw.
    assert_eq!(ctx.frame(&mut target, &mut app).damaged, 0.0);
    // Non-white pixels from both the logo and the red tinted icon are present.
    let pixels = &target.snapshot().pixels;
    let non_white = pixels.iter().filter(|&&p| (p & 0x00ff_ffff) != 0x00ff_ffff).count();
    assert!(
        non_white > 400,
        "expected rendered SVG pixels, got {non_white}"
    );
    let red_pixels = pixels
        .iter()
        .filter(|&&p| {
            let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
            r > 180 && g < 80 && b < 80
        })
        .count();
    assert!(
        red_pixels > 40,
        "expected red tinted icon stroke pixels, got {red_pixels}"
    );
}

#[test]
fn invalid_and_oversized_svg_return_errors() {
    assert!(Bitmap::from_svg(b"not svg", 24, 24).is_err());
    assert!(Bitmap::from_svg(b"<svg><rect/></svg>", 0, 24).is_err());
    assert!(Bitmap::from_svg(b"<svg><rect/></svg>", 24, 0).is_err());
    let err = Bitmap::from_svg(b"<svg><rect/></svg>", 10_000, 10_000).unwrap_err();
    assert!(!err.to_string().is_empty());
}
