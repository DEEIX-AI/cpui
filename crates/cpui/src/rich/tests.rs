//! Measuring across runs, keeping tags whole, and the order of the pieces of a line.

use cpui_render::{Direction, Font, FontSet, FontSystem};

use super::{Line, Piece, Run, RunKind, RunWidths, has_rtl};
use crate::wrap::{Measure, break_lines};

const SIZE: f32 = 14.0;

fn fonts() -> FontSystem {
    FontSystem::new(&FontSet::default()).unwrap()
}

/// Runs of `kind` and padding `pad` over `text`, cut at `cuts`.
fn runs(text: &str, cuts: &[(usize, RunKind, f32)]) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut from = 0;
    for (i, &(to, kind, pad)) in cuts.iter().enumerate() {
        let to = if i + 1 == cuts.len() { text.len() } else { to };
        let mut run = Run::new((from as u32, to as u32), kind);
        run.look.font = Font::ui(SIZE);
        run.look.pad = pad;
        runs.push(run);
        from = to;
    }
    runs
}

#[test]
fn a_range_measures_as_its_runs_with_their_padding() {
    let fonts = fonts();
    let text = "plain code";
    let runs = runs(text, &[(6, RunKind::Text, 0.0), (10, RunKind::Code, 4.0)]);
    let mut widths = RunWidths {
        fonts: &fonts,
        runs: &runs,
        base: 0,
        font: Font::ui(SIZE),
    };
    let m = |s: &str| fonts.measure(Font::ui(SIZE), s);
    let whole = widths.width(text, 0..text.len());
    assert!((whole - (m("plain ") + m("code") + 8.0)).abs() < 0.01);
    // Only the side of a run inside the range has its padding.
    let start = widths.width(text, 3..8);
    assert!((start - (m("in ") + m("co") + 4.0)).abs() < 0.01);
    assert_eq!(widths.width(text, 3..3), 0.0);
}

#[test]
fn a_tag_keeps_its_words_together_and_breaks_beside() {
    let fonts = fonts();
    let text = "ask @ada lovelace now";
    let cuts = [
        (4, RunKind::Text, 0.0),
        (17, RunKind::Tag, 6.0),
        (0, RunKind::Text, 0.0),
    ];
    let runs = runs(text, &cuts);
    let widths = RunWidths {
        fonts: &fonts,
        runs: &runs,
        base: 0,
        font: Font::ui(SIZE),
    };
    assert!(!widths.glued(4) && widths.glued(9) && !widths.glued(17));
    let tag = widths_of(&fonts, &runs, text, 4..17);
    let mut lines = Vec::new();
    // Room for "ask @ada" but not the whole tag.
    let narrow = tag - 1.0 + fonts.measure(Font::ui(SIZE), "ask ");
    break_lines(text, narrow, widths, |r| lines.push(&text[r]));
    assert_eq!(lines, ["ask", "@ada lovelace", "now"]);
}

fn widths_of(fonts: &FontSystem, runs: &[Run], text: &str, range: std::ops::Range<usize>) -> f32 {
    let mut widths = RunWidths {
        fonts,
        runs,
        base: 0,
        font: Font::ui(SIZE),
    };
    widths.width(text, range)
}

#[test]
fn right_to_left_text_is_found() {
    assert!(has_rtl("hello שלום"));
    assert!(has_rtl("مرحبا"));
    assert!(has_rtl("a\u{2067}b"));
    assert!(!has_rtl("hello, 你好, café"));
}

/// Lays out all of `text` as one line in `dir`.
fn lay_out(fonts: &FontSystem, text: &str, runs: &[Run], dir: Direction) -> Vec<Piece> {
    let line = Line {
        fonts,
        strings: text,
        runs,
        first_run: 0,
        font: Font::ui(SIZE),
    };
    let (mut order, mut pieces) = (Vec::new(), Vec::new());
    let width = line.lay_out((0, text.len() as u32), dir, 0, &mut order, &mut pieces);
    let last = pieces.last().map_or(0.0, |p| p.x + p.w + p.pads.1);
    assert!((width - last).abs() < 0.01, "pieces fill the line");
    assert!(pieces.windows(2).all(|w| w[0].x < w[1].x), "left to right");
    pieces
}

#[test]
fn pieces_follow_the_visual_order() {
    let fonts = fonts();
    let text = "abc שלום עולם def";
    let cuts = [
        (4, RunKind::Text, 0.0),
        (13, RunKind::Link, 0.0),
        (0, RunKind::Text, 0.0),
    ];
    let runs = runs(text, &cuts);
    let parts = |pieces: &[Piece]| -> Vec<String> {
        (pieces.iter())
            .map(|p| text[p.text.0 as usize..p.text.1 as usize].to_owned())
            .collect()
    };
    // The Hebrew words read from the right, so the run holding the first is the right piece.
    let pieces = lay_out(&fonts, text, &runs, Direction::Ltr);
    assert_eq!(parts(&pieces), ["abc ", "עולם", "שלום ", " def"]);
    let rtl: Vec<_> = pieces.iter().map(|p| p.rtl).collect();
    assert_eq!(rtl, [false, true, true, false]);
    // In a right-to-left paragraph "def" ends the line, on its left.
    let pieces = lay_out(&fonts, text, &runs, Direction::Rtl);
    assert_eq!(parts(&pieces).first().map(String::as_str), Some("def"));
    assert_eq!(parts(&pieces).last().map(String::as_str), Some("abc"));
}

#[test]
fn padding_goes_on_the_outer_sides_of_a_run() {
    let fonts = fonts();
    let text = "run code";
    let runs = runs(text, &[(4, RunKind::Text, 0.0), (8, RunKind::Code, 4.0)]);
    let pieces = lay_out(&fonts, text, &runs, Direction::Ltr);
    assert_eq!(pieces[1].pads, (4.0, 4.0));
    // A run broken over two lines has room only where it starts and where it ends.
    let line = Line {
        fonts: &fonts,
        strings: text,
        runs: &runs,
        first_run: 0,
        font: Font::ui(SIZE),
    };
    let (mut order, mut pieces) = (Vec::new(), Vec::new());
    line.lay_out((0, 6), Direction::Ltr, 0, &mut order, &mut pieces);
    line.lay_out((6, 8), Direction::Ltr, 1, &mut order, &mut pieces);
    let pads: Vec<_> = pieces.iter().map(|p| p.pads).collect();
    assert_eq!(pads, [(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)]);
}

#[test]
fn a_tab_reaches_its_stop_from_the_start_of_the_line_across_runs() {
    let fonts = fonts();
    let text = "ii\tc";
    let runs = runs(text, &[(1, RunKind::Text, 0.0), (4, RunKind::Link, 0.0)]);
    let stop = 4.0 * fonts.measure(Font::ui(SIZE), "0");
    // The second run starts after the first "i", yet its tab ends where one of the whole line would.
    let pieces = lay_out(&fonts, text, &runs, Direction::Ltr);
    assert_eq!(pieces.last().unwrap().x, stop);
    let whole = widths_of(&fonts, &runs, text, 0..text.len());
    assert_eq!(whole, stop + fonts.measure(Font::ui(SIZE), "c"));
}

#[test]
fn a_word_split_across_runs_of_one_font_is_shaped_as_one() {
    let fonts = fonts();
    // An Arabic word is laid out at its joined width whether it comes in one run or two of the
    // same font, so its letters keep the forms they take within the word.
    let word = "مرحبا";
    let whole = {
        let mut run = Run::new((0, word.len() as u32), RunKind::Text);
        run.look.font = Font::ui(SIZE);
        vec![run]
    };
    let expected: f32 = lay_out(&fonts, word, &whole, Direction::Rtl).iter().map(|p| p.w).sum();
    for at in [2, 4, 6] {
        let mut first = Run::new((0, at), RunKind::Text);
        first.look.font = Font::ui(SIZE);
        let mut second = Run::new((at, word.len() as u32), RunKind::Text);
        second.look.font = Font::ui(SIZE);
        let split: f32 = lay_out(&fonts, word, &[first, second], Direction::Rtl)
            .iter()
            .map(|p| p.w)
            .sum();
        assert!(
            (split - expected).abs() < 0.01,
            "split at {at}: {split} against {expected}"
        );
    }
}

#[test]
fn a_cluster_spanning_runs_keeps_its_full_byte_range_and_caret_end() {
    // Minimal COLR font mapping U+1F469 and U+1F4BB so emoji sequences form one cluster
    // deterministically even on machines without a system color emoji font.
    fn emoji_stub() -> &'static [u8] {
        static BYTES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        BYTES
            .get_or_init(|| {
                let mut head = [0u8; 54];
                head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
                head[18..20].copy_from_slice(&1000u16.to_be_bytes());
                head[44..46].copy_from_slice(&8u16.to_be_bytes());
                head[48..50].copy_from_slice(&2i16.to_be_bytes());

                let mut hhea = [0u8; 36];
                hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
                hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
                hhea[10..12].copy_from_slice(&500u16.to_be_bytes());
                hhea[34..36].copy_from_slice(&2u16.to_be_bytes());

                let mut maxp = [0u8; 32];
                maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                maxp[4..6].copy_from_slice(&2u16.to_be_bytes());

                let hmtx: Vec<u8> =
                    [500u16, 0, 500, 0].into_iter().flat_map(u16::to_be_bytes).collect();
                let mut cmap = Vec::with_capacity(52);
                for v in [0u16, 1, 3, 10] {
                    cmap.extend_from_slice(&v.to_be_bytes());
                }
                cmap.extend_from_slice(&12u32.to_be_bytes());
                for v in [12u16, 0] {
                    cmap.extend_from_slice(&v.to_be_bytes());
                }
                for v in [40u32, 0, 2, 0x1F469, 0x1F469, 1, 0x1F4BB, 0x1F4BB, 1] {
                    cmap.extend_from_slice(&v.to_be_bytes());
                }
                let mut colr = Vec::with_capacity(14);
                colr.extend_from_slice(&[0, 0, 0, 0]);
                colr.extend_from_slice(&14u32.to_be_bytes());
                colr.extend_from_slice(&14u32.to_be_bytes());
                colr.extend_from_slice(&0u16.to_be_bytes());

                let tables: [(&[u8; 4], &[u8]); 8] = [
                    (b"COLR", &colr),
                    (b"cmap", &cmap),
                    (b"glyf", &[0, 0]),
                    (b"head", &head),
                    (b"hhea", &hhea),
                    (b"hmtx", &hmtx),
                    (b"loca", &[0; 6]),
                    (b"maxp", &maxp),
                ];
                let mut out = Vec::new();
                out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
                for v in [tables.len() as u16, 128, 3, 0] {
                    out.extend_from_slice(&v.to_be_bytes());
                }
                let mut offset = 12 + tables.len() * 16;
                for (tag, data) in tables {
                    out.extend_from_slice(tag);
                    out.extend_from_slice(&0u32.to_be_bytes());
                    out.extend_from_slice(&(offset as u32).to_be_bytes());
                    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
                    offset += (data.len() + 3) & !3;
                }
                for (_, data) in tables {
                    out.extend_from_slice(data);
                    out.resize((out.len() + 3) & !3, 0);
                }
                out
            })
            .as_slice()
    }

    let mut set = FontSet::default();
    set.ui = vec![
        cpui_render::FontSpec::Bytes(include_bytes!("../../../../assets/fonts/Inter-Regular.ttf")),
        cpui_render::FontSpec::Bytes(include_bytes!(
            "../../../../assets/fonts/NotoSansArabic-Subset.ttf"
        )),
        cpui_render::FontSpec::Bytes(emoji_stub()),
    ];
    let fonts = FontSystem::new(&set).unwrap();

    // Combining mark split from its non-ASCII base across two runs leaves one cluster.
    let single = "é\u{0308}";
    let single_runs = runs(single, &[(2, RunKind::Text, 0.0), (4, RunKind::Text, 0.0)]);
    let pieces = lay_out(&fonts, single, &single_runs, Direction::Ltr);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].text, (0, single.len() as u32));
    let laid = super::Laid {
        strings: single,
        runs: &single_runs,
        first_run: 0,
        pieces: &pieces,
        lines: &[(0, single.len() as u32)],
        start: 0,
        left: 0.0,
        top: 0.0,
        line: 20.0,
        advance: 20.0,
    };
    let end_x = laid.point(&fonts, single.len(), true).0;
    assert!(
        (end_x - pieces[0].w).abs() < 0.01,
        "end caret {end_x} should match piece width {}",
        pieces[0].w
    );

    // When another character follows in the second run, the split cluster stays in the first piece
    // and the trailing character begins at the next cluster boundary.
    let multi = "äé\u{0308}ö";
    let multi_runs = runs(
        multi,
        &[
            (2, RunKind::Text, 0.0),
            (4, RunKind::Text, 0.0),
            (8, RunKind::Text, 0.0),
        ],
    );
    let pieces = lay_out(&fonts, multi, &multi_runs, Direction::Ltr);
    let ranges: Vec<_> = pieces.iter().map(|p| p.text).collect();
    assert_eq!(ranges, [(0, 2), (2, 6), (6, 8)]);

    // In a right-to-left group, a ZWJ sequence split across runs belongs to the run holding its
    // first byte and carries the full sequence byte range.
    let rtl = "العربية👩‍💻";
    let ar_len = "العربية".len();
    let woman_end = ar_len + "👩‍".len();
    let rtl_runs = runs(
        rtl,
        &[
            (ar_len, RunKind::Text, 0.0),
            (woman_end, RunKind::Text, 0.0),
            (rtl.len(), RunKind::Text, 0.0),
        ],
    );
    let pieces = lay_out(&fonts, rtl, &rtl_runs, Direction::Rtl);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].run, 1);
    assert_eq!(pieces[0].text, (ar_len as u32, rtl.len() as u32));
    assert_eq!(pieces[1].run, 0);
    assert_eq!(pieces[1].text, (0, ar_len as u32));
}
