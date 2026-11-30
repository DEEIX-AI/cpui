//! Tests of `glyphs`, with a glyph count helper for cache reuse tests.

use super::*;
use crate::FontSet;

impl GlyphCache {
    pub(crate) fn cached(&self) -> usize {
        self.glyphs.len()
    }
}

#[test]
fn emoji_sequences_are_composed_by_the_emoji_font() {
    let fonts = Fonts::load(&FontSet::default()).expect("the system has a monospace font");
    let mut cache = GlyphCache::new(fonts);
    // Nothing to compare without a color emoji font.
    if cache.fonts.emoji_face().is_none() || cache.shaped("😀\u{fe0f}").is_none() {
        return;
    }
    let size = 20.0;
    let single = cache.lookup_styled(FontKind::Ui, FontStyle::default(), size, '😀').advance;
    assert!(single > 0.0);
    for unit in [
        "❤\u{fe0f}",
        "👍\u{1f3fd}",
        "👨\u{200d}👩\u{200d}👧",
        "🇨🇳",
        "1\u{fe0f}\u{20e3}",
    ] {
        let Some(shaped) = cache.shaped(unit) else {
            continue;
        };
        // Only these two compose in every emoji font; others may yield several glyphs.
        if matches!(unit, "❤\u{fe0f}" | "👍\u{1f3fd}") {
            assert_eq!(shaped.glyphs.len(), 1, "{unit:?}");
        }
        assert!(shaped.advance() > 0.0, "{unit:?}");
        let width = cache.measure(FontKind::Ui, FontStyle::default(), size, unit);
        assert!((width - shaped.advance() * size).abs() < 0.01);
        // Surrounding text adds linearly: measure and draw segment alike.
        let around = cache.measure(
            FontKind::Ui,
            FontStyle::default(),
            size,
            &format!("a{unit}b"),
        );
        let ends = cache.measure(FontKind::Ui, FontStyle::default(), size, "ab");
        assert!((around - ends - width).abs() < 0.01, "{unit:?}");
    }
    // Two layers, the second moving back, take one layer's width.
    let layered = Shaped {
        slot: 0,
        glyphs: vec![(1, 0.0, 0.0, 1.0), (2, -1.0, 0.0, 1.0)],
    };
    assert!((layered.advance() - 1.0).abs() < 1e-6);
    // Text presentation is not composed; its width is that of the visible characters.
    assert!(cache.shaped("a\u{fe0f}").is_none());
    let plain = cache.measure(FontKind::Ui, FontStyle::default(), size, "a");
    let marked = cache.measure(FontKind::Ui, FontStyle::default(), size, "a\u{fe0f}");
    assert!((plain - marked).abs() < 0.01);
}

#[test]
fn the_sequence_cache_keeps_entries_in_use_across_generations() {
    let fonts = Fonts::load(&FontSet::default()).expect("the system has a monospace font");
    let mut cache = GlyphCache::new(fonts);
    let kept = "a\u{fe0f}";
    cache.shaped(kept);
    // `kept`, used while two generations fill, stays in the new one.
    for code in 0..2 * SEQUENCE_ENTRIES as u32 {
        let c = char::from_u32(0x4e00 + code).unwrap();
        cache.shaped(&format!("{c}\u{fe0f}"));
        cache.shaped(kept);
        assert!(cache.sequences[0].contains_key(kept));
    }
    assert!(cache.sequences[0].len() <= SEQUENCE_ENTRIES);
    assert!(cache.sequences[1].len() <= SEQUENCE_ENTRIES);
}

#[test]
fn colr_pixels_become_straight_alpha() {
    // swash edge pixel: true color about (255, 204, 75) at 37% coverage.
    let mut data = [95, 76, 28, 95, 0, 0, 0, 0, 254, 0, 0, 254];
    unpremultiply(&mut data);
    let [edge, empty, full] = [&data[0..4], &data[4..8], &data[8..12]];
    assert_eq!(edge[0], 255);
    assert!((200..=206).contains(&edge[1]), "{edge:?}");
    assert!((73..=77).contains(&edge[2]), "{edge:?}");
    assert_eq!(
        empty,
        [0, 0, 0, 0],
        "a fully transparent pixel is unchanged"
    );
    assert_eq!(full, [255, 0, 0, 255], "a fully covered pixel is opaque");
}

/// Per-character advances of shaped text come from the drawn line: they add up to the measured
/// width, and each running sum is where the next glyph is drawn.
#[test]
fn advances_of_shaped_text_follow_the_line() {
    let mut cache = GlyphCache::new(Fonts::load(&FontSet::default()).unwrap());
    let (kind, style, size) = (FontKind::Ui, FontStyle::default(), 24.0);
    let text = "AVATAR To";
    let chars: Vec<char> = text.chars().collect();
    let mut advances = Vec::new();
    cache.advances(kind, style, size, &chars, &mut advances);
    assert_eq!(advances.len(), chars.len());
    let sum: f32 = advances.iter().sum();
    let width = cache.measure(kind, style, size, text);
    assert!((sum - width).abs() < 1e-3, "{sum} {width}");

    let line = cache.line(kind, style, size, text, None);
    assert_eq!(line.glyphs.len(), chars.len(), "one glyph per letter");
    let mut pen = 0.0;
    for (glyph, advance) in line.glyphs.iter().zip(&advances) {
        assert!(
            (glyph.x - pen).abs() < 1e-3,
            "{} at {} not {pen}",
            glyph.base,
            glyph.x
        );
        pen += advance;
    }
    // System interface fonts kern these pairs, which per-character advances would miss.
    let plain: f32 = chars.iter().map(|&c| cache.lookup_styled(kind, style, size, c).advance).sum();
    if cfg!(target_vendor = "apple") {
        assert!(sum < plain - 1.0, "{sum} {plain}");
    }
}

/// Text laid out per character adds up to its measured width too, squeezed punctuation and
/// emoji sequences included.
#[test]
fn advances_of_unshaped_text_add_up_to_the_measured_width() {
    let mut cache = GlyphCache::new(Fonts::load(&FontSet::default()).unwrap());
    let (kind, style, size) = (FontKind::Ui, FontStyle::default(), 20.0);
    for text in ["你好，「世界」。", "1👍🏽2", "12:30"] {
        let chars: Vec<char> = text.chars().collect();
        let mut advances = Vec::new();
        cache.advances(kind, style, size, &chars, &mut advances);
        assert_eq!(advances.len(), chars.len(), "{text}");
        let sum: f32 = advances.iter().sum();
        let width = cache.measure(kind, style, size, text);
        assert!((sum - width).abs() < 1e-3, "{text}: {sum} {width}");
    }
}

fn contextual_fonts() -> FontSet {
    use std::sync::OnceLock;

    use crate::FontSpec;
    use crate::text::test_font::font_with_glyphs;

    static LATIN: OnceLock<Vec<u8>> = OnceLock::new();
    static CJK: OnceLock<Vec<u8>> = OnceLock::new();
    let latin = LATIN.get_or_init(|| {
        let glyphs: Vec<_> = "abcx01 —“”±≤★×".chars().map(|c| (c, 500, [0, 0, 500, 700])).collect();
        font_with_glyphs("TestContextLatin", &glyphs)
    });
    let cjk = CJK.get_or_init(|| {
        let glyphs: Vec<_> = "处不好仅01 —±≤★×。Ａ・ー￩"
            .chars()
            .map(|c| {
                let ink = if c == '。' {
                    [100, 0, 400, 300]
                } else {
                    [0, 0, 1000, 700]
                };
                (c, 1000, ink)
            })
            .chain([
                ('“', 1000, [600, 400, 900, 700]),
                ('”', 1000, [100, 400, 400, 700]),
            ])
            .collect();
        font_with_glyphs("TestContextCJK", &glyphs)
    });
    FontSet {
        ui: vec![FontSpec::Bytes(latin), FontSpec::Bytes(cjk)],
        mono: vec![FontSpec::Bytes(latin)],
        ..FontSet::default()
    }
}

fn check_run(text: &str, expected: &[f32]) {
    use crate::{Color, Font, Renderer};

    let font = Font::ui(20.0);
    let chars: Vec<_> = text.chars().collect();
    for scale in [1.0, 2.0] {
        let mut renderer =
            Renderer::offscreen_with(250.0, 40.0, scale, Color::hex(0), &contextual_fonts())
                .unwrap();
        renderer.draw(|frame| {
            let all = frame.bounds();
            let width = frame.measure(font, text);
            let advances = frame.advances(font, &chars);
            let pen = frame.text(font, (10.0, 30.0), text, Color::hex(0xffffff), all);
            let sum: f32 = advances.iter().sum();
            assert!(
                (width - sum).abs() < 0.01,
                "{text:?} at {scale}: {width} vs {sum}"
            );
            assert!(
                (width + 10.0 - pen).abs() < 0.01,
                "{text:?} at {scale}: pen {pen}"
            );
            assert_eq!(advances.len(), expected.len(), "{text:?} at {scale}");
            assert!(
                advances.iter().zip(expected).all(|(actual, want)| (actual - want).abs() < 0.01),
                "{text:?} at {scale}: {advances:?}, expected {expected:?}"
            );
            assert!((frame.advance(font, '—') - 10.0).abs() < 0.01);
        });
    }
}

#[test]
fn contextual_dashes_follow_cjk_in_either_text_path() {
    check_run("处——不", &[20.0; 4]);
    check_run("a处——不", &[10.0, 20.0, 20.0, 20.0, 20.0]);
}

#[test]
fn contextual_quotes_use_the_nearest_cjk_neighbour() {
    check_run("x“好”", &[10.0, 20.0, 20.0, 20.0]);
    check_run("“好”", &[20.0; 3]);
    check_run("a “b” c", &[10.0; 7]);
}

#[test]
fn contextual_punctuation_can_use_the_following_font() {
    check_run("——不仅", &[20.0; 4]);
    check_run("——不仅a", &[20.0, 20.0, 20.0, 20.0, 10.0]);
    for text in ["Ａ——", "・——", "ー——"] {
        check_run(text, &[20.0; 3]);
    }
    check_run("￩——a", &[20.0, 10.0, 10.0, 10.0]);
    check_run("好1—— 好", &[20.0, 10.0, 10.0, 10.0, 10.0, 20.0]);
}

#[test]
fn contextual_runs_keep_the_stack_order_for_other_neutral_characters() {
    check_run("好1 ±≤★×", &[20.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0]);
    check_run(
        "a好1 ±≤★×",
        &[10.0, 20.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0],
    );
    check_run("a好 不", &[10.0, 20.0, 10.0, 20.0]);
    check_run("aＡ1", &[10.0, 20.0, 10.0]);
}

#[test]
fn contextual_quotes_squeeze_using_the_drawn_glyph() {
    check_run("好。”a", &[20.0, 10.0, 20.0, 10.0]);
    check_run("好。”", &[20.0, 10.0, 20.0]);
}

#[test]
fn contextual_carets_use_the_full_run() {
    use crate::{Color, Direction, Font, Renderer};

    let renderer =
        Renderer::offscreen_with(250.0, 40.0, 1.0, Color::hex(0), &contextual_fonts()).unwrap();
    let fonts = renderer.font_system();
    let font = Font::ui(20.0);
    for (text, expected) in [("——好", [0.0, 20.0, 40.0]), ("好。”", [0.0, 20.0, 30.0])] {
        for ((at, _), x) in text.char_indices().zip(expected) {
            let actual = fonts.caret_x(font, text, Direction::Ltr, at);
            assert!(
                (actual - x).abs() < 0.01,
                "{text:?} at {at}: {actual} vs {x}"
            );
            assert_eq!(
                fonts.index_at(font, text, Direction::Ltr, x),
                at,
                "{text:?}"
            );
        }
    }
}
