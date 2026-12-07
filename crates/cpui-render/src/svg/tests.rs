//! Tests for the built-in SVG parser and rasterizer.

use crate::{Color, OutlineFonts, Rect, Svg};

fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn parses_size_and_view_box_defaults() {
    let explicit = Svg::parse(br#"<svg width="40" height="20" viewBox="0 0 10 5"></svg>"#).unwrap();
    assert_eq!(explicit.size(), (40.0, 20.0));
    assert_eq!(explicit.view_box(), Some(Rect::new(0.0, 0.0, 10.0, 5.0)));

    let from_vb = Svg::parse(br#"<svg viewBox="2 4 24 12"></svg>"#).unwrap();
    assert_eq!(from_vb.size(), (24.0, 12.0));
    assert_eq!(from_vb.view_box(), Some(Rect::new(2.0, 4.0, 24.0, 12.0)));

    let one_side = Svg::parse(br#"<svg width="48" viewBox="0 0 24 12"></svg>"#).unwrap();
    assert_eq!(one_side.size(), (48.0, 24.0));

    let empty = Svg::parse(br#"<svg></svg>"#).unwrap();
    assert_eq!(empty.size(), (300.0, 150.0));
    assert_eq!(empty.view_box(), None);
}

#[test]
fn rejects_invalid_documents_and_dimensions() {
    assert!(Svg::parse(b"").is_err());
    assert!(Svg::parse(b"not xml").is_err());
    assert!(Svg::parse(b"<html></html>").is_err());
    assert!(Svg::parse(b"<svg><g></svg>").is_err());
    assert!(Svg::parse(&[0xff, 0xfe]).is_err());

    let deep = format!("{}<rect/>{}", "<svg>".repeat(80), "</svg>".repeat(80));
    assert!(Svg::parse(deep.as_bytes()).is_err());

    let svg = Svg::parse(br#"<svg viewBox="0 0 10 10"></svg>"#).unwrap();
    assert!(svg.render(0, 10).is_err());
    assert!(svg.render(10, 0).is_err());
    assert!(svg.render(10_000, 10_000).is_err());
}

#[test]
fn renders_basic_shapes_and_colors() {
    let doc = br##"<?xml version="1.0" encoding="UTF-8"?>
    <!-- comment -->
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
        <rect x="0" y="0" width="20" height="20" fill="#f00"/>
        <circle cx="30" cy="10" r="8" fill="rgb(0, 255, 0)"/>
        <ellipse cx="10" cy="30" rx="8" ry="6" fill="hsl(240, 100%, 50%)"/>
        <polygon points="22,22 38,22 38,38 22,38" fill="rebeccapurple"/>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(40, 40).unwrap();
    assert_eq!(pixel(&rgba, 40, 10, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&rgba, 40, 30, 10), [0, 255, 0, 255]);
    assert_eq!(pixel(&rgba, 40, 10, 30), [0, 0, 255, 255]);
    assert_eq!(pixel(&rgba, 40, 30, 30), [0x66, 0x33, 0x99, 255]);
    // Unpainted corner outside the circle stays transparent.
    assert_eq!(pixel(&rgba, 40, 39, 0)[3], 0);
}

#[test]
fn current_color_tints_fills_and_strokes() {
    let doc = br#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round">
        <line x1="4" y1="12" x2="20" y2="12"/>
        <circle cx="12" cy="12" r="2" fill="currentColor" stroke="none"/>
    </svg>"#;
    let svg = Svg::parse(doc).unwrap();
    let blue = svg.render_tinted(24, 24, Color::hex(0x1d4ed8)).unwrap();
    let center = pixel(&blue, 24, 12, 12);
    assert_eq!(center, [0x1d, 0x4e, 0xd8, 255]);
    assert_eq!(pixel(&blue, 24, 0, 0), [0, 0, 0, 0]);
}

#[test]
fn path_commands_including_arcs_compact_flags_scientific_and_evenodd() {
    // Compact elliptical arc flags (`a8 8 0 018 8`), scientific notation (`1e1`), and evenodd hole.
    let doc = br#"<svg viewBox="0 0 40 40">
        <path fill="blue" fill-rule="evenodd"
              d="M2,2 H38 V38 H2 Z M12,12 h1.6e1 v16 h-16 z"/>
        <path fill="none" stroke="red" stroke-width="3"
              d="M4 20 a16 16 0 0132 0"/>
    </svg>"#;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(40, 40).unwrap();
    // Outer ring is blue.
    assert_eq!(pixel(&rgba, 40, 6, 6), [0, 0, 255, 255]);
    // Inner evenodd hole is transparent.
    assert_eq!(pixel(&rgba, 40, 20, 25), [0, 0, 0, 0]);
    // Top of the arc around (20, 4) is red.
    assert_eq!(pixel(&rgba, 40, 20, 4), [255, 0, 0, 255]);
}

#[test]
fn transforms_and_preserve_aspect_ratio_place_geometry() {
    let doc = br#"<svg viewBox="0 0 10 10" preserveAspectRatio="xMaxYMid meet">
        <g transform="translate(5, 5) rotate(90)">
            <rect x="-5" y="-5" width="5" height="5" fill="lime"/>
        </g>
    </svg>"#;
    // Rendered into 20×10 with xMaxYMid: viewBox occupies x=[10..20], y=[0..10].
    // Rect [-5..0, -5..0] rotated +90 deg clockwise around origin goes to [0..5, -5..0],
    // then translated (+5, +5) -> [5..10, 0..5] in viewBox -> [15..20, 0..5] in output.
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(20, 10).unwrap();
    assert_eq!(pixel(&rgba, 20, 2, 2)[3], 0, "left margin is empty");
    assert_eq!(pixel(&rgba, 20, 17, 2), [0, 255, 0, 255]);
    assert_eq!(pixel(&rgba, 20, 12, 7)[3], 0);
}

#[test]
fn linear_and_radial_gradients_with_href_and_spread() {
    let doc = br##"<svg viewBox="0 0 40 20">
        <defs>
            <linearGradient id="stops">
                <stop offset="0%" stop-color="#ff0000"/>
                <stop offset="100%" stop-color="#0000ff"/>
            </linearGradient>
            <linearGradient id="lin" href="#stops" x1="0" y1="0" x2="1" y2="0"/>
            <radialGradient id="rad" cx="0.5" cy="0.5" r="0.5">
                <stop offset="0" stop-color="white"/>
                <stop offset="1" stop-color="black"/>
            </radialGradient>
        </defs>
        <rect x="0" y="0" width="20" height="20" fill="url(#lin)"/>
        <rect x="20" y="0" width="20" height="20" fill="url(#rad)"/>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(40, 20).unwrap();
    let left = pixel(&rgba, 40, 0, 10);
    let right = pixel(&rgba, 40, 19, 10);
    assert!(
        left[0] > 230 && left[2] < 25,
        "left should be red: {left:?}"
    );
    assert!(
        right[2] > 230 && right[0] < 25,
        "right should be blue: {right:?}"
    );

    let center = pixel(&rgba, 40, 30, 10);
    let corner = pixel(&rgba, 40, 20, 0);
    assert!(
        center[0] > 220 && center[1] > 220,
        "radial center bright: {center:?}"
    );
    assert!(
        corner[0] < 30 && corner[1] < 30,
        "radial corner dark: {corner:?}"
    );
}

#[test]
fn group_opacity_isolates_overlapping_children() {
    let doc = br#"<svg viewBox="0 0 20 20">
        <g opacity="0.5">
            <rect x="0" y="0" width="20" height="20" fill="red"/>
            <rect x="0" y="0" width="20" height="20" fill="red"/>
        </g>
    </svg>"#;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(20, 20).unwrap();
    let p = pixel(&rgba, 20, 10, 10);
    // Isolated group opacity yields ~128 alpha (50%), NOT ~191 (75% double-blended).
    assert!(
        (120..=135).contains(&p[3]),
        "group opacity should not double-blend overlapping children: {p:?}"
    );
    assert!(
        p[0] > 240 && p[1] < 10 && p[2] < 10,
        "unpremultiplied red: {p:?}"
    );
}

#[test]
fn clip_path_masks_children() {
    let doc = br#"<svg viewBox="0 0 20 20">
        <defs>
            <clipPath id="half">
                <rect x="0" y="0" width="10" height="20"/>
            </clipPath>
        </defs>
        <rect x="0" y="0" width="20" height="20" fill="red" clip-path="url(#half)"/>
    </svg>"#;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(20, 20).unwrap();
    assert_eq!(pixel(&rgba, 20, 5, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&rgba, 20, 15, 10), [0, 0, 0, 0]);
}

#[test]
fn defs_symbol_use_and_cycle_guard() {
    let doc = br##"<svg viewBox="0 0 40 20">
        <defs>
            <symbol id="dot" viewBox="0 0 10 10">
                <circle cx="5" cy="5" r="5"/>
            </symbol>
            <g id="loop">
                <use href="#loop"/>
            </g>
        </defs>
        <use href="#dot" x="0" y="0" width="20" height="20" fill="red"/>
        <use href="#dot" x="20" y="0" width="20" height="20" fill="blue"/>
        <use href="#loop"/>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(40, 20).unwrap();
    assert_eq!(pixel(&rgba, 40, 10, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&rgba, 40, 30, 10), [0, 0, 255, 255]);
}

#[test]
fn stylesheet_and_inline_style_precedence() {
    let doc = br#"<svg viewBox="0 0 30 10">
        <style>
            rect { fill: red; }
            .mid { fill: lime; }
            #last { fill: blue; }
        </style>
        <rect x="0" y="0" width="10" height="10"/>
        <rect x="10" y="0" width="10" height="10" class="mid"/>
        <rect x="20" y="0" width="10" height="10" class="mid" id="last" style="fill: #ffff00"/>
    </svg>"#;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(30, 10).unwrap();
    assert_eq!(pixel(&rgba, 30, 5, 5), [255, 0, 0, 255]);
    assert_eq!(pixel(&rgba, 30, 15, 5), [0, 255, 0, 255]);
    assert_eq!(pixel(&rgba, 30, 25, 5), [255, 255, 0, 255]);
}

#[test]
fn renders_text_with_outline_fonts() {
    let doc = br##"<svg viewBox="0 0 80 32">
        <text x="40" y="24" font-family="sans-serif" font-size="22" font-weight="bold"
              text-anchor="middle" fill="#111111">Hi</text>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let fonts = OutlineFonts::new();
    let rgba = svg.render_with_fonts(80, 32, Color::hex(0), &fonts).unwrap();
    let painted = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 64).count();
    assert!(
        painted > 20,
        "expected glyph pixels to be drawn, got {painted}"
    );
}

#[test]
fn renders_repository_logo_svg() {
    const LOGO: &[u8] = include_bytes!("../../../../docs/images/logo.svg");
    let svg = Svg::parse(LOGO).unwrap();
    assert_eq!(svg.size(), (64.0, 64.0));
    let rgba = svg.render(64, 64).unwrap();
    let painted = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
    assert!(
        painted > 500,
        "logo should paint visible geometry: {painted}"
    );
    // Outer corners of the 64×64 logo are transparent.
    assert_eq!(pixel(&rgba, 64, 0, 0)[3], 0);
}

#[test]
fn radial_focal_point_spread_repeat_and_object_bbox_nested_clip() {
    let doc = br##"<svg viewBox="0 0 40 20">
        <defs>
            <linearGradient id="rep" x1="0" y1="0" x2="0.5" y2="0" spreadMethod="repeat">
                <stop offset="0%" stop-color="red"/>
                <stop offset="50%" stop-color="red"/>
                <stop offset="50%" stop-color="blue"/>
                <stop offset="100%" stop-color="blue"/>
            </linearGradient>
            <radialGradient id="focal" cx="0.5" cy="0.5" r="0.5" fx="0.2" fy="0.5">
                <stop offset="0%" stop-color="white"/>
                <stop offset="100%" stop-color="black"/>
            </radialGradient>
            <clipPath id="outer">
                <rect x="0" y="0" width="20" height="10"/>
            </clipPath>
            <clipPath id="inner" clipPathUnits="objectBoundingBox">
                <rect x="0.5" y="0" width="0.5" height="1"/>
            </clipPath>
        </defs>
        <g clip-path="url(#outer)">
            <rect x="0" y="0" width="20" height="20" fill="url(#rep)" clip-path="url(#inner)"/>
        </g>
        <rect x="20" y="0" width="20" height="20" fill="url(#focal)"/>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(40, 20).unwrap();
    // Nested clip restricts left rect to x=[10..20], y=[0..10].
    assert_eq!(pixel(&rgba, 40, 5, 5)[3], 0, "clipped by inner");
    assert_eq!(pixel(&rgba, 40, 15, 15)[3], 0, "clipped by outer");
    // Inside x=[10..20], repeat gradient restarts at red (x=10..15) then blue (x=15..20).
    assert!(pixel(&rgba, 40, 12, 5)[0] > 230);
    assert!(pixel(&rgba, 40, 17, 5)[2] > 230);
    // Focal point at fx=0.2 (x=24) is brighter than symmetric opposite (x=36).
    assert!(pixel(&rgba, 40, 24, 10)[0] > pixel(&rgba, 40, 36, 10)[0] + 60);
}

#[test]
fn dashed_stroke_and_colored_tspan() {
    let doc = br##"<svg viewBox="0 0 80 40">
        <line x1="0" y1="8" x2="80" y2="8" stroke="black" stroke-width="4" stroke-dasharray="10px 10px"/>
        <text x="4" y="34" font-family="sans-serif" font-size="22" fill="#ff0000">A<tspan fill="#0000ff">B</tspan></text>
    </svg>"##;
    let svg = Svg::parse(doc).unwrap();
    let rgba = svg.render(80, 40).unwrap();
    // Dash on [0..10], gap on [10..20], dash on [20..30].
    assert_eq!(pixel(&rgba, 80, 5, 8)[3], 255);
    assert_eq!(pixel(&rgba, 80, 15, 8)[3], 0);
    assert_eq!(pixel(&rgba, 80, 25, 8)[3], 255);
    // Both red ('A') and blue ('B') pixels appear in the text band.
    let mut red_px = 0usize;
    let mut blue_px = 0usize;
    for y in 12..40 {
        for x in 0..80 {
            let p = pixel(&rgba, 80, x, y);
            if p[3] > 128 && p[0] > 200 && p[2] < 50 {
                red_px += 1;
            }
            if p[3] > 128 && p[2] > 200 && p[0] < 50 {
                blue_px += 1;
            }
        }
    }
    assert!(
        red_px > 10 && blue_px > 10,
        "expected red ({red_px}) and blue ({blue_px}) tspan ink"
    );
}
