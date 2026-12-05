//! Tests of fades, captures and checkerboards.

use crate::{Capture, Color, Rect, Renderer};

fn renderer(width: f32, height: f32) -> Renderer {
    Renderer::offscreen(width, height, 1.0, Color::hex(0x000000)).expect("a font is installed")
}

#[test]
fn opaque_checkers_with_large_cells_fill_the_visible_first_square() {
    let first = Color::hex(0xff0000);
    let second = Color::hex(0x0000ff);
    for scale in [1.0, 1.25, 2.0] {
        for cell in [2_147_483_648.0, 4_294_967_296.0, f32::MAX, f32::INFINITY] {
            let draw = |checker| {
                let mut renderer =
                    Renderer::offscreen(8.0, 8.0, scale, Color::hex(0x000000)).unwrap();
                renderer.draw(|frame| {
                    let rect = Rect::new(-2.0, -2.0, 12.0, 12.0);
                    let clip = Rect::new(2.0, 2.0, 4.0, 4.0);
                    if checker {
                        frame.checker(rect, cell, (first, second), clip);
                    } else {
                        frame.rect_clipped(rect, 0.0, first, clip);
                    }
                });
                renderer.snapshot().unwrap().pixels.clone()
            };
            assert_eq!(draw(true), draw(false), "cell {cell}, scale {scale}");
        }
    }
}

/// A translucent checkerboard draws only the squares inside the clip, colored by their place in
/// the whole rectangle.
#[test]
fn translucent_checkers_draw_only_the_visible_cells() {
    let (first, second) = (Color::hex(0xff0000), Color::hex(0x0000ff));
    let draw = |rect: Rect| {
        let mut renderer = renderer(8.0, 8.0);
        renderer.draw(|frame| {
            let clip = Rect::new(2.0, 2.0, 4.0, 4.0);
            frame.with_opacity(0.5, |frame| frame.checker(rect, 2.0, (first, second), clip));
        });
        renderer.snapshot().unwrap().pixels.clone()
    };
    // Two squares above and left of the clip: (2, 2) is in row 2, column 2, so `first`.
    let pixels = draw(Rect::new(-2.0, -2.0, 12.0, 12.0));
    let at = |x: usize, y: usize| pixels[y * 8 + x] & 0xff_ffff;
    // `second` covers the rectangle and `first` goes on top, so only `first` squares are red.
    let (red, blue) = (at(2, 2), at(4, 2));
    assert!(red >> 16 > 0, "{red:06x}");
    assert!(blue & 0xff > 0 && blue >> 16 == 0, "{blue:06x}");
    assert_eq!((at(4, 4), at(2, 4)), (red, blue));
    assert_eq!((at(1, 2), at(6, 2), at(2, 6)), (0, 0, 0));
    // A rectangle of about a hundred million squares draws the same, at once.
    let huge = Rect::new(-20_002.0, -20_002.0, 40_012.0, 40_012.0);
    assert_eq!(draw(huge), pixels);
}

#[test]
fn fading_toward_a_backdrop_keeps_overlaps_opaque() {
    let mut renderer = renderer(4.0, 1.0);
    renderer.draw(|frame| {
        frame.with_fade(Color::hex(0xffffff), 0.5, |frame| {
            frame.rect(Rect::new(0.0, 0.0, 2.0, 1.0), Color::hex(0x000000));
            frame.rect(Rect::new(1.0, 0.0, 2.0, 1.0), Color::hex(0x000000));
        });
    });
    let pixels = &renderer.snapshot().unwrap().pixels;
    // Halfway from white to black, overlap included; outside stays black.
    let grey = pixels[0] & 0xff;
    assert!(grey.abs_diff(128) <= 1, "{grey}");
    assert_eq!(pixels[..3], [pixels[0]; 3]);
    assert_eq!(pixels[3] & 0xff_ffff, 0);
}

#[test]
fn captures_restore_where_they_were_taken() {
    let mut renderer = renderer(6.0, 2.0);
    renderer.draw(|frame| {
        let card = Rect::new(1.0, 0.0, 2.0, 2.0);
        frame.rect(card, Color::hex(0x2040ff));
        let mut saved = Capture::default();
        frame.capture_into(card, &mut saved);
        assert!(saved.covers(card, 1.0));
        frame.rect(frame.bounds(), Color::hex(0x000000));
        frame.restore(&saved, Color::hex(0x000000).alpha(0.0));
    });
    let pixels = &renderer.snapshot().unwrap().pixels;
    let row: Vec<u32> = pixels[..6].iter().map(|p| p & 0xff_ffff).collect();
    assert_eq!(row, [0, 0x2040ff, 0x2040ff, 0, 0, 0]);
}
