//! Draws the layout tree in preorder.

use std::hash::{Hash, Hasher};

use cpui_render::{
    Color, Corners, Direction, Font, Frame, LineCap, PathList, Rect, Stroke, StrokeStyle,
};

use crate::app::App;
use crate::context::Context;
use crate::element::{Cmd, Content, ReplayPath};
use crate::style::{Align, BorderStyle, Style};
use crate::theme::Theme;
use crate::ui::Shapes;

/// What painting reads from a theme. Everything else is resolved into styles while building, so
/// damage compares these for a node built under a scoped theme.
pub(crate) struct Ink {
    foreground: Color,
    muted_foreground: Color,
    surface: Color,
    border_strong: Color,
    accent: Color,
    accent_hover: Color,
    accent_foreground: Color,
    pub(crate) ring: Color,
    pub(crate) selection: Color,
    radius_sm: f32,
}

impl Ink {
    pub(crate) fn of(theme: &Theme) -> Ink {
        Ink {
            foreground: theme.foreground,
            muted_foreground: theme.muted_foreground,
            surface: theme.surface,
            border_strong: theme.border_strong,
            accent: theme.accent,
            accent_hover: theme.accent_hover,
            accent_foreground: theme.accent_foreground,
            ring: theme.ring,
            selection: theme.selection,
            radius_sm: theme.radius_sm,
        }
    }
}

impl Hash for Ink {
    fn hash<H: Hasher>(&self, h: &mut H) {
        let colors = [
            self.foreground,
            self.muted_foreground,
            self.surface,
            self.border_strong,
            self.accent,
            self.accent_hover,
            self.accent_foreground,
            self.ring,
            self.selection,
        ];
        for c in colors {
            [c.r, c.g, c.b, c.a].map(f32::to_bits).hash(h);
        }
        self.radius_sm.to_bits().hash(h);
    }
}

pub(crate) fn paint<A: App>(ctx: &Context, frame: &mut Frame<'_>, app: &mut A) {
    // Base rects go first; the renderer skips them when filling the background.
    if !ctx.base.is_empty() {
        frame.base(&ctx.base);
    }
    // Floating layers stack in declaration order.
    for layer in 0..=ctx.top_layer {
        paint_layer(ctx, frame, app, layer);
    }
}

fn paint_layer<A: App>(ctx: &Context, frame: &mut Frame<'_>, app: &mut A, layer: u16) {
    paint_range(ctx, frame, app, layer, 0, ctx.tree.nodes.len());
}

fn paint_range<A: App>(
    ctx: &Context,
    frame: &mut Frame<'_>,
    app: &mut A,
    layer: u16,
    mut i: usize,
    end: usize,
) {
    while i < end {
        if ctx.layers[i] != layer {
            i += 1;
            continue;
        }
        let node = &ctx.tree.nodes[i];
        let out = node.style.outset() + ctx.elements[i].overflow();
        let r = node.rect;
        let reach = Rect::new(r.x - out, r.y - out, r.w + 2.0 * out, r.h + 2.0 * out);
        let seen = ctx.clips[i].intersect(reach);
        if seen.w <= 0.0 || seen.h <= 0.0 || ctx.opacities[i] <= 0.0 {
            // An invisible clipping container hides its whole subtree.
            i = if node.style.clip || ctx.opacities[i] <= 0.0 {
                node.end as usize
            } else {
                i + 1
            };
            continue;
        }
        let has_inner = i + 1 < node.end as usize || !matches!(ctx.elements[i], Content::Box);
        if node.style.clip && node.style.radius.max() > 0.0 && has_inner {
            paint_rounded_clip(ctx, frame, app, layer, i);
            i = node.end as usize;
            continue;
        }
        in_place(ctx, frame, i, |frame, rect, clip| {
            paint_node(ctx, frame, app, i, rect, clip, true);
        });
        i += 1;
    }
}

/// Runs `paint` for node `i` at its opacity, where it would be unscrolled, moved by the whole
/// physical pixels its scroll areas move it by, so that it covers the same pixels, moved, and they
/// can be copied. `paint` gets the rect to draw and the clip.
fn in_place(
    ctx: &Context,
    frame: &mut Frame<'_>,
    i: usize,
    paint: impl FnOnce(&mut Frame<'_>, Rect, Rect),
) {
    let run = |frame: &mut Frame<'_>| {
        let rect = ctx.tree.nodes[i].rect;
        let ((x, y), shift) = ctx.tree.drawn[i];
        if shift == (0, 0) {
            return paint(frame, rect, ctx.clips[i]);
        }
        let clip = ctx.clips_px[i];
        // A custom area draws where the app knows it is, so its pixels are not copied.
        if matches!(ctx.elements[i], Content::Custom { .. }) {
            return frame.shifted((0, 0), clip, |f| paint(f, rect, ctx.clips[i]));
        }
        let s = frame.scale();
        let (x0, y0, x1, y1) = clip;
        let (dx, dy) = shift;
        let unscrolled = Rect::new(x, y, rect.w, rect.h);
        let within = Rect::new(
            (x0 - dx) as f32 / s,
            (y0 - dy) as f32 / s,
            (x1 - x0) as f32 / s,
            (y1 - y0) as f32 / s,
        );
        frame.shifted(shift, clip, |f| paint(f, unscrolled, within));
    };
    match ctx.opacities[i] {
        opacity if opacity < 1.0 => frame.with_opacity(opacity, run),
        _ => run(frame),
    }
}

/// Paints a clipping container with rounded corners and its subtree on `layer`: its shadow and
/// ring around it, then its background square and its children clipped to the corners, then its
/// border over them.
fn paint_rounded_clip<A: App>(
    ctx: &Context,
    frame: &mut Frame<'_>,
    app: &mut A,
    layer: u16,
    i: usize,
) {
    let node = &ctx.tree.nodes[i];
    let style = &node.style;
    if style.shadow.is_some() || style.ring.is_some() {
        in_place(ctx, frame, i, |frame, rect, clip| {
            decorate_outer(frame, style, rect, clip)
        });
    }
    let ((x, y), shift) = ctx.tree.drawn[i];
    let unscrolled = Rect::new(x, y, node.rect.w, node.rect.h);
    let border = style.border.filter(|&(w, c)| w > 0.0 && c.a > 0.0);
    frame.within_rounded(unscrolled, style.radius, shift, ctx.clips_px[i], |frame| {
        let filled = style.background.is_some() || style.gradient.is_some();
        if filled || !matches!(ctx.elements[i], Content::Box) {
            in_place(ctx, frame, i, |frame, rect, clip| {
                if let Some(bg) = style.background {
                    frame.rect_clipped(rect, 0.0, bg, clip);
                }
                if let Some(gradient) = style.gradient {
                    let w = solid_width(style);
                    let (stops, n) = gradient.stops();
                    let inner = rect.inset(w, w);
                    frame.fill_gradient(inner, 0.0, gradient.shape, &stops[..n], clip);
                }
                paint_node(ctx, frame, app, i, rect, clip, false);
            });
        }
        paint_range(ctx, frame, app, layer, i + 1, node.end as usize);
        if let Some((w, color)) = border {
            in_place(ctx, frame, i, |frame, rect, clip| {
                match style.border_style {
                    BorderStyle::Solid => {
                        paint_clipped_border(frame, rect, style.radius, w, color, clip)
                    }
                    broken => {
                        paint_broken_border(frame, rect, style.radius, (w, color, broken), clip)
                    }
                }
            });
        }
    });
}

/// Paints node `i` in `rect` within `clip`, with its background, border and shadow when
/// `decorated`.
fn paint_node<A: App>(
    ctx: &Context,
    frame: &mut Frame<'_>,
    app: &mut A,
    i: usize,
    rect: Rect,
    clip: Rect,
    decorated: bool,
) {
    let theme = ctx.ink(i);
    let style = &ctx.tree.nodes[i].style;
    let visible = clip.intersect(rect);
    if decorated && !ctx.based[i] {
        decorate(frame, style, rect, clip);
    }

    let inner = ctx.tree.nodes[i].content_in(rect);
    match &ctx.elements[i] {
        Content::Box => {}
        content @ Content::Rich { pieces, .. } => {
            let parts = crate::rich::Paint {
                theme,
                strings: &ctx.strings,
                runs: &ctx.runs,
                pieces: &ctx.pieces[pieces.start as usize..pieces.end as usize],
            };
            crate::rich::paint(frame, &parts, content, inner, clip);
        }
        Content::Text {
            text,
            font,
            color,
            lines,
            ellipsis,
            metrics,
            align,
            selection,
            highlights,
            ..
        } => {
            let face = *font;
            let whole = &ctx.strings[text.start as usize..text.end as usize];
            let mut paragraphs = crate::wrap::Paragraphs::new(whole);
            let mut dir_of = |a: u32| paragraphs.dir((a - text.start) as usize);
            // Left-to-right lines aligned to the start need no measuring.
            let start = |frame: &mut Frame<'_>, s: &str, dir: Direction, ellipsis: bool| {
                if *align == Align::Start && !dir.is_rtl() {
                    return inner.x;
                }
                let mut w = frame.measure(face, s);
                if ellipsis {
                    w += frame.measure(face, crate::wrap::ELLIPSIS);
                }
                inner.x + crate::wrap::align_offset(*align, (inner.w - w).max(0.0), dir)
            };
            // Highlights and selection of the line `s` at byte `a` of `strings`, top left `(x, top)`.
            let selected = (text.start + selection.start, text.start + selection.end);
            let h_spans = &ctx.text_highlights[highlights.start as usize..highlights.end as usize];
            let m = frame.metrics(face);
            let line = metrics.line;
            let thickness = (face.size / 14.0).max(1.0);
            let paint_bg = |frame: &mut Frame<'_>, (a, s): (u32, &str), dir, x: f32, top: f32| {
                let end = a + s.len() as u32;
                for span in h_spans {
                    let Some(bg) = span.background else {
                        continue;
                    };
                    let (sa, sb) = (text.start + span.start, text.start + span.end);
                    let lo = sa.max(a) as usize - a as usize;
                    let hi = sb.min(end).saturating_sub(a) as usize;
                    if lo < hi {
                        let (bands, n) = spans(frame, face, s, dir, lo..hi);
                        for &(x1, x2) in &bands[..n] {
                            let band = Rect::new(x + x1, top, x2 - x1, line);
                            frame.rect_clipped(band, 0.0, bg, clip);
                        }
                    }
                }
                let lo = selected.0.max(a) as usize - a as usize;
                let hi = (selected.1.min(end)).saturating_sub(a) as usize;
                if lo < hi {
                    let (bands, n) = spans(frame, face, s, dir, lo..hi);
                    for &(x1, x2) in &bands[..n] {
                        let band = Rect::new(x + x1, top, x2 - x1, line);
                        frame.rect_clipped(band, 0.0, theme.selection, clip);
                    }
                }
            };
            let paint_fg =
                |frame: &mut Frame<'_>, (a, s): (u32, &str), dir, x: f32, baseline: f32| {
                    if h_spans.is_empty() {
                        return;
                    }
                    let end = a + s.len() as u32;
                    let under_y = baseline + (m.descent * 0.4).max(1.0);
                    let strike_y = baseline - m.x_height / 2.0 - thickness / 2.0;
                    for span in h_spans {
                        if span.underline.is_none() && span.strikethrough.is_none() {
                            continue;
                        }
                        let (sa, sb) = (text.start + span.start, text.start + span.end);
                        let lo = sa.max(a) as usize - a as usize;
                        let hi = sb.min(end).saturating_sub(a) as usize;
                        if lo < hi {
                            let (bands, n) = spans(frame, face, s, dir, lo..hi);
                            for &(x1, x2) in &bands[..n] {
                                if let Some(c) = span.underline {
                                    frame.rect_clipped(
                                        Rect::new(x + x1, under_y, x2 - x1, thickness),
                                        0.0,
                                        c,
                                        clip,
                                    );
                                }
                                if let Some(c) = span.strikethrough {
                                    frame.rect_clipped(
                                        Rect::new(x + x1, strike_y, x2 - x1, thickness),
                                        0.0,
                                        c,
                                        clip,
                                    );
                                }
                            }
                        }
                    }
                };
            // Draws the line `(a, b)` of `strings` at `top` and `baseline`, ending with an
            // ellipsis if `ends`: at the text's end, so on the left for right-to-left.
            let mut draw = |frame: &mut Frame<'_>, (a, b): (u32, u32), top, baseline, ends| {
                let s = &ctx.strings[a as usize..b as usize];
                let dir = dir_of(a);
                let x = start(frame, s, dir, ends);
                let ell = crate::wrap::ELLIPSIS;
                let lead = if ends && dir.is_rtl() {
                    frame.text(face, (x, baseline), ell, *color, clip) - x
                } else {
                    0.0
                };
                paint_bg(frame, (a, s), dir, x + lead, top);
                let end = frame.text_line(face, (x + lead, baseline), s, dir, *color, clip);
                paint_fg(frame, (a, s), dir, x + lead, baseline);
                if ends && !dir.is_rtl() {
                    frame.text(face, (end, baseline), ell, *color, clip);
                }
            };
            let lines = &ctx.lines[lines.start as usize..lines.end as usize];
            if lines.len() <= 1 {
                let top = inner.y + (inner.h - line) / 2.0;
                let baseline = baseline_of(frame, top, &m, line);
                let first = lines.first().copied().unwrap_or((text.start, text.end));
                draw(frame, first, top, baseline, *ellipsis);
            } else {
                let advance = metrics.advance;
                let mut baseline = baseline_of(frame, inner.y, &m, line);
                for (i, &bytes) in lines.iter().enumerate() {
                    let top = inner.y + i as f32 * advance;
                    draw(
                        frame,
                        bytes,
                        top,
                        baseline,
                        *ellipsis && i + 1 == lines.len(),
                    );
                    baseline += advance;
                }
            }
        }
        Content::Input {
            text,
            preedit,
            preedit_cursor,
            caret,
            selection,
            lines,
            caret_at,
            scroll,
            advance,
            placeholder,
            focused,
            size,
            highlights,
        } => {
            let area = clip.intersect(inner);
            let m = frame.metrics(Font::ui(*size));
            let line = (m.ascent + m.descent).ceil();
            let thickness = (*size / 14.0).max(1.0);
            let h_spans = &ctx.text_highlights[highlights.start as usize..highlights.end as usize];
            let color = if *placeholder {
                theme.muted_foreground
            } else {
                theme.foreground
            };
            let strings = &ctx.strings;
            let p = &strings[preedit.start as usize..preedit.end as usize];
            let lines = &ctx.input_lines[lines.start as usize..lines.end as usize];
            let (sel, at) = (
                text.start + selection.start..text.start + selection.end,
                text.start + caret,
            );
            let caret_line = lines.iter().rposition(|&(a, _)| a <= at).unwrap_or(0);
            let x0 = inner.x - scroll.0;
            let value = &strings[text.start as usize..text.end as usize];
            let face = Font::ui(*size);
            let mut paragraphs = crate::wrap::Paragraphs::new(value);
            // With preedit text, the line that draws it sets the caret.
            let mut caret_x = inner.x + caret_at.0;
            for (i, &(a, b)) in lines.iter().enumerate() {
                let top = inner.y + i as f32 * advance - scroll.1;
                if top + line < area.y || top > area.bottom() {
                    continue;
                }
                let baseline = baseline_of(frame, top, &m, line);
                let s = &strings[a as usize..b as usize];
                let dir = paragraphs.dir((a - text.start) as usize);
                let composing_line = i == caret_line && !p.is_empty();
                // Range highlight backgrounds sit behind user selection and glyphs.
                if !*placeholder && !composing_line {
                    for span in h_spans {
                        let Some(bg) = span.background else {
                            continue;
                        };
                        let (sa, sb) = (text.start + span.start, text.start + span.end);
                        let lo = sa.max(a) as usize - a as usize;
                        let hi = sb.min(b).saturating_sub(a) as usize;
                        if lo < hi {
                            let (bands, n) = spans(frame, face, s, dir, lo..hi);
                            for &(x1, x2) in &bands[..n] {
                                let band = Rect::new(x0 + x1, top, x2 - x1, line);
                                frame.rect_clipped(band, 0.0, bg, area);
                            }
                        }
                    }
                }
                // A selection crossing the line end extends, to include the newline.
                let (lo, hi) = (sel.start.max(a), sel.end.min(b));
                if *focused && !sel.is_empty() && (lo < hi || (sel.start <= b && sel.end > b)) {
                    let range = (lo.min(b) - a) as usize..(hi.max(lo) - a) as usize;
                    let (bands, n) = spans(frame, face, s, dir, range);
                    for &(x1, x2) in &bands[..n] {
                        let band = Rect::new(x0 + x1, top, x2 - x1, line);
                        frame.rect_clipped(band, 0.0, theme.selection, area);
                    }
                    if sel.end > b {
                        let tail = *size * 0.3;
                        let end = x0 + frame.caret_x(face, s, dir, s.len());
                        let x = if dir.is_rtl() { end - tail } else { end };
                        let band = Rect::new(x, top, tail, line);
                        frame.rect_clipped(band, 0.0, theme.selection, area);
                    }
                }
                if composing_line {
                    // Shape preedit with the text, for correct bidi and Arabic joining.
                    let head = &strings[a as usize..at as usize];
                    let tail = &strings[at as usize..b as usize];
                    let composed = [head, p, tail].concat();
                    let at = (head.len(), head.len() + p.len());
                    frame.text_line(face, (x0, baseline), &composed, dir, color, area);
                    let (bands, n) = spans(frame, face, &composed, dir, at.0..at.1);
                    for &(x1, x2) in &bands[..n] {
                        let underline = Rect::new(x0 + x1, baseline + 2.0, x2 - x1, 1.0);
                        frame.rect_clipped(underline, 0.0, theme.foreground, area);
                    }
                    // Thicker underline on the segment being converted; the caret ends it.
                    let (from, to) = (preedit_cursor.0 as usize, preedit_cursor.1 as usize);
                    if from < to {
                        let segment = at.0 + from..at.0 + to;
                        let (bands, n) = spans(frame, face, &composed, dir, segment);
                        for &(x1, x2) in &bands[..n] {
                            let underline = Rect::new(x0 + x1, baseline + 2.0, x2 - x1, 2.0);
                            frame.rect_clipped(underline, 0.0, theme.foreground, area);
                        }
                    }
                    caret_x = x0 + frame.caret_x(face, &composed, dir, at.0 + to);
                } else {
                    frame.text_line(face, (x0, baseline), s, dir, color, area);
                    if !*placeholder && !h_spans.is_empty() {
                        let under_y = baseline + (m.descent * 0.4).max(1.0);
                        let strike_y = baseline - m.x_height / 2.0 - thickness / 2.0;
                        for span in h_spans {
                            if span.underline.is_none() && span.strikethrough.is_none() {
                                continue;
                            }
                            let (sa, sb) = (text.start + span.start, text.start + span.end);
                            let lo = sa.max(a) as usize - a as usize;
                            let hi = sb.min(b).saturating_sub(a) as usize;
                            if lo < hi {
                                let (bands, n) = spans(frame, face, s, dir, lo..hi);
                                for &(x1, x2) in &bands[..n] {
                                    if let Some(c) = span.underline {
                                        frame.rect_clipped(
                                            Rect::new(x0 + x1, under_y, x2 - x1, thickness),
                                            0.0,
                                            c,
                                            area,
                                        );
                                    }
                                    if let Some(c) = span.strikethrough {
                                        frame.rect_clipped(
                                            Rect::new(x0 + x1, strike_y, x2 - x1, thickness),
                                            0.0,
                                            c,
                                            area,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if *focused {
                let y = inner.y + caret_at.1;
                let bar = Rect::new(caret_x, y + (line - m.ascent - m.descent) / 2.0, 1.5, line);
                frame.rect_clipped(bar, 0.0, theme.accent, area);
            }
        }
        Content::Check {
            checked,
            mixed,
            hover,
        } => check(frame, theme, rect, clip, (*checked, *mixed, *hover)),
        Content::Radio { on, hover } => radio(frame, theme, rect, clip, *on, *hover),
        Content::Switch { on, hover, press } => {
            switch(frame, theme, rect, clip, (*on, *hover, *press))
        }
        Content::Drawing { cmds, .. } => {
            let paths = (&ctx.paths, ctx.replay_path);
            for cmd in &ctx.cmds[cmds.start as usize..cmds.end as usize] {
                replay(frame, cmd, &ctx.strings, paths, (rect.x, rect.y), visible);
            }
        }
        Content::Image(bitmap) => {
            // Drawn smaller, the copy averaged to the size.
            let bitmap = ctx.images.get(bitmap, inner, ctx.scale).unwrap_or(bitmap);
            let (w, h) = bitmap.size();
            frame.pixels_scaled(inner, w, h, bitmap.rgba(), visible);
        }
        Content::Custom { key, .. } => {
            let key = *key;
            frame.within(visible, |frame| app.paint(key, frame, rect));
        }
    }
}

fn decorate_outer(frame: &mut Frame<'_>, style: &Style, rect: Rect, clip: Rect) {
    let radius = style.radius;
    let opaque = style.background.is_some_and(|c| c.a >= 1.0);
    if let Some(s) = style.shadow {
        // A shadow shows around the box only, whatever the box is filled with.
        let covered = Some(frame.covered(rect, radius));
        frame.within(clip, |f| {
            f.shadow(rect, radius, s.blur, s.offset, s.color, covered)
        });
    }
    if let Some((w, color)) = style.ring {
        let outer = Rect::new(rect.x - w, rect.y - w, rect.w + 2.0 * w, rect.h + 2.0 * w);
        if opaque || radius.max() <= 0.0 {
            // Skipping the box is enough: an opaque fill covers its corners next.
            let covered = frame.covered(rect, radius);
            let around = radius.map(|r| r + w);
            frame.within(clip, |f| f.rect_except(outer, around, color, covered));
        } else {
            // One path, so a translucent ring has no darker seams where its parts meet.
            let middle = rect.inset(-w / 2.0, -w / 2.0);
            let path = Stroke::rounded_rect(middle, radius.map(|r| r + w / 2.0));
            frame.stroke(&path, w, color, clip);
        }
    }
}

/// Paints a border inside `rect` within an active outer rounded clip, leaving the inner rounded
/// area untouched so its inner edge antialiases directly onto the clipped children.
fn paint_clipped_border(
    frame: &mut Frame<'_>,
    rect: Rect,
    radius: Corners,
    width: f32,
    color: Color,
    clip: Rect,
) {
    let inner = rect.inset(width, width);
    if inner.w <= 0.0 || inner.h <= 0.0 {
        frame.rect_clipped(rect, 0.0, color, clip);
        return;
    }
    let covered = frame.covered(inner, 0.0);
    frame.within(clip, |f| {
        f.rect_except(rect, 0.0, color, covered);
        f.round_corners(inner, radius.map(|r| (r - width).max(0.0)), color);
    });
}

fn decorate(frame: &mut Frame<'_>, style: &Style, rect: Rect, clip: Rect) {
    let radius = style.radius;
    let opaque = style.background.is_some_and(|c| c.a >= 1.0);
    decorate_outer(frame, style, rect, clip);
    let solid = style.border.filter(|_| style.border_style == BorderStyle::Solid);
    match (solid, style.background) {
        // Opaque: fill with the border color, then inside, so the inner edge antialiases into it.
        (Some((w, border)), Some(bg)) if opaque => {
            frame.rect_clipped(rect, radius, border, clip);
            frame.rect_clipped(rect.inset(w, w), radius.map(|r| (r - w).max(0.0)), bg, clip);
        }
        (Some((w, border)), bg) => {
            if let Some(bg) = bg {
                frame.rect_clipped(rect, radius, bg, clip);
            }
            if radius.max() > 0.0 {
                outline(frame, rect, radius, w, border, clip);
            } else {
                let covered = frame.covered(rect.inset(w, w), 0.0);
                frame.within(clip, |f| f.rect_except(rect, 0.0, border, covered));
            }
        }
        (None, Some(bg)) => frame.rect_clipped(rect, radius, bg, clip),
        (None, None) => {}
    }
    if let Some(gradient) = style.gradient {
        let w = solid_width(style);
        let inner = radius.map(|r| (r - w).max(0.0));
        let (stops, n) = gradient.stops();
        frame.fill_gradient(rect.inset(w, w), inner, gradient.shape, &stops[..n], clip);
    }
    if let Some((w, color)) = style.border.filter(|_| solid.is_none()) {
        paint_broken_border(frame, rect, radius, (w, color, style.border_style), clip);
    }
}

/// The width of a solid border, which a gradient stays inside; dashes and dots are drawn over it.
fn solid_width(style: &Style) -> f32 {
    match (style.border, style.border_style) {
        (Some((w, _)), BorderStyle::Solid) => w,
        _ => 0.0,
    }
}

/// Draws a dashed or dotted border inside `rect`, its pattern stretched to fit the edges evenly.
fn paint_broken_border(
    frame: &mut Frame<'_>,
    rect: Rect,
    radius: Corners,
    (width, color, kind): (f32, Color, BorderStyle),
    clip: Rect,
) {
    let middle = rect.inset(width / 2.0, width / 2.0);
    if width <= 0.0 || middle.w <= 0.0 || middle.h <= 0.0 {
        return;
    }
    let limit = middle.w.min(middle.h) / 2.0;
    let radius = radius.map(|r| (r - width / 2.0).clamp(0.0, limit));
    let arcs: f32 = radius.to_array().iter().sum();
    let length = 2.0 * (middle.w + middle.h) - (2.0 - std::f32::consts::FRAC_PI_2) * arcs;
    let (period, cap) = match kind {
        BorderStyle::Dotted => (2.0 * width, LineCap::Round),
        _ => (6.0 * width, LineCap::Butt),
    };
    // A whole number of periods, so the pattern does not break where the outline starts.
    let period = length / (length / period).round().max(1.0);
    let dashes = match kind {
        BorderStyle::Dotted => [0.0, period],
        _ => [period / 2.0, period / 2.0],
    };
    let style = StrokeStyle::new(width).cap(cap).dash(&dashes, 0.0);
    frame.stroke_rounded(middle, radius, style, color, clip);
}

/// Strokes `width` inside a rounded rect, leaving the inside clear, each pixel once so that a
/// translucent border has no darker seams: the sides between the corners, and in each corner's
/// square an arc, or a square rounded outside where the radius is under `width`. The squares end
/// on whole physical pixels, where the sides start.
fn outline(
    frame: &mut Frame<'_>,
    rect: Rect,
    radius: Corners,
    width: f32,
    color: Color,
    clip: Rect,
) {
    let limit = (rect.w / 2.0).min(rect.h / 2.0);
    if width >= limit {
        return frame.rect_clipped(rect, radius, color, clip);
    }
    let radius = radius.map(|r| r.clamp(0.0, limit));
    let scale = frame.scale();
    // Toward the corner, so that a side takes over before its arc ends.
    let (before, after) = (
        |v: f32| (v * scale).floor() / scale,
        |v: f32| (v * scale).ceil() / scale,
    );
    // A quarter of a physical pixel, so a clip on a pixel edge rounds to it.
    let nudge = 0.25 / scale;
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.right(), rect.bottom());
    let [tl, tr, br, bl] = radius.to_array();
    let reach = |r: f32| r.max(width);
    let (left, right) = (before(x0 + reach(tl)), after(x1 - reach(tr)));
    let (left_b, right_b) = (before(x0 + reach(bl)), after(x1 - reach(br)));
    let (top, bottom) = (before(y0 + reach(tl)), after(y1 - reach(bl)));
    let (top_r, bottom_r) = (before(y0 + reach(tr)), after(y1 - reach(br)));
    for edge in [
        Rect::new(left, y0, right - left, width),
        Rect::new(left_b, y1 - width, right_b - left_b, width),
        Rect::new(x0, top, width, bottom - top),
        Rect::new(x1 - width, top_r, width, bottom_r - top_r),
    ] {
        frame.rect_clipped(edge, 0.0, color, clip);
    }
    let quarter = std::f32::consts::FRAC_PI_2;
    let out = width + 1.0;
    // Each corner: its radius, the arc's center and start, and its square, reaching outward.
    for (r, (cx, cy), from, (a, b, c, d), corner) in [
        (
            tl,
            (x0 + tl, y0 + tl),
            -2.0 * quarter,
            (x0 - out, y0 - out, left, top),
            0,
        ),
        (
            tr,
            (x1 - tr, y0 + tr),
            -quarter,
            (right, y0 - out, x1 + out, top_r),
            1,
        ),
        (
            br,
            (x1 - br, y1 - br),
            0.0,
            (right_b, bottom_r, x1 + out, y1 + out),
            2,
        ),
        (
            bl,
            (x0 + bl, y1 - bl),
            quarter,
            (x0 - out, bottom, left_b, y1 + out),
            3,
        ),
    ] {
        let square = Rect::new(
            a + nudge,
            b + nudge,
            c - a - 2.0 * nudge,
            d - b - 2.0 * nudge,
        );
        let square = clip.intersect(square);
        if r >= width {
            let arc = Stroke::Arc(cx, cy, r - width / 2.0, from, from + quarter);
            frame.stroke(&[arc], width, color, square);
        } else {
            // All border: the square of the corner, rounded on its outer corner only.
            let mut radii = [0.0; 4];
            radii[corner] = r;
            frame.rect_clipped(rect, radii, color, square);
        }
    }
}

/// The edge of a checkbox or radio: stronger under the pointer, then the accent as it fills.
fn choice_edge(theme: &Ink, on: f32, hover: f32) -> Color {
    let off = theme.border_strong.mix(theme.muted_foreground, 0.5 * hover);
    off.mix(theme.accent.mix(theme.accent_hover, hover), on)
}

/// `checked` (0–1) fades in the fill and mark.
fn check(
    frame: &mut Frame<'_>,
    theme: &Ink,
    rect: Rect,
    clip: Rect,
    (checked, mixed, hover): (f32, f32, f32),
) {
    let r = theme.radius_sm;
    frame.rect_clipped(rect, r, choice_edge(theme, checked, hover), clip);
    let fill = theme.accent.mix(theme.accent_hover, hover);
    frame.rect_clipped(
        rect.inset(1.0, 1.0),
        r - 1.0,
        theme.surface.mix(fill, checked),
        clip,
    );
    if checked > 0.0 {
        let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
        let mark = [
            Stroke::Line(x + 0.27 * w, y + 0.52 * h, x + 0.44 * w, y + 0.69 * h),
            Stroke::Line(x + 0.44 * w, y + 0.69 * h, x + 0.74 * w, y + 0.33 * h),
        ];
        let ink = theme.accent_foreground;
        if mixed < 1.0 {
            frame.stroke(&mark, 1.8, ink.alpha(checked * (1.0 - mixed)), clip);
        }
        if mixed > 0.0 {
            let dash = [Stroke::Line(
                x + 0.28 * w,
                y + 0.5 * h,
                x + 0.72 * w,
                y + 0.5 * h,
            )];
            frame.stroke(&dash, 1.8, ink.alpha(checked * mixed), clip);
        }
    }
}

/// `on` (0–1) fades in the fill and dot.
fn radio(frame: &mut Frame<'_>, theme: &Ink, rect: Rect, clip: Rect, on: f32, hover: f32) {
    let r = rect.h / 2.0;
    frame.rect_clipped(rect, r, choice_edge(theme, on, hover), clip);
    let fill = theme.surface.mix(theme.accent.mix(theme.accent_hover, hover), on);
    frame.rect_clipped(rect.inset(1.0, 1.0), r - 1.0, fill, clip);
    if on > 0.0 {
        let d = rect.h * 0.38 * on;
        let dot = Rect::new(
            rect.x + (rect.w - d) / 2.0,
            rect.y + (rect.h - d) / 2.0,
            d,
            d,
        );
        frame.rect_clipped(dot, d / 2.0, theme.accent_foreground, clip);
    }
}

/// `on` (0–1) moves the knob and blends the track.
fn switch(
    frame: &mut Frame<'_>,
    theme: &Ink,
    rect: Rect,
    clip: Rect,
    (on, hover, press): (f32, f32, f32),
) {
    // The track deepens under the pointer.
    let off = theme.border_strong.mix(theme.muted_foreground, 0.3 * hover);
    let track = off.mix(theme.accent.mix(theme.accent_hover, hover), on);
    frame.rect_clipped(rect, rect.h / 2.0, track, clip);
    // Held, the knob stretches along its way, as if about to move.
    let d = rect.h - 4.0;
    let w = d + 4.0 * press;
    let knob = Rect::new(rect.x + 2.0 + on * (rect.w - 4.0 - w), rect.y + 2.0, w, d);
    frame.within(clip, |f| {
        f.shadow(knob, d / 2.0, 2.0, 1.0, Color::hex(0).alpha(0.18), None)
    });
    // White on the neutral track; on the accent it takes the accent's text color for contrast.
    let color = Color::hex(0xffffff).mix(theme.accent_foreground, on);
    frame.rect_clipped(knob, d / 2.0, color, clip);
}

/// Replays `cmd` offset by the canvas origin.
fn replay(
    frame: &mut Frame<'_>,
    cmd: &Cmd,
    strings: &str,
    (paths, replay_path): (&PathList, Option<ReplayPath>),
    (ox, oy): (f32, f32),
    clip: Rect,
) {
    match *cmd {
        Cmd::Rect {
            rect,
            color,
            radius,
        } => {
            frame.rect_clipped(
                Rect::new(rect.x + ox, rect.y + oy, rect.w, rect.h),
                radius,
                color,
                clip,
            );
        }
        Cmd::Line {
            from,
            to,
            width,
            color,
        } => {
            frame.stroke(
                &[Stroke::Line(from.0 + ox, from.1 + oy, to.0 + ox, to.1 + oy)],
                width,
                color,
                clip,
            );
        }
        Cmd::Circle {
            center,
            radius,
            width,
            color,
        } => {
            frame.stroke(
                &[Stroke::Circle(center.0 + ox, center.1 + oy, radius)],
                width,
                color,
                clip,
            );
        }
        Cmd::Text {
            at,
            text,
            font,
            color,
        } => {
            let m = frame.metrics(font);
            let s = &strings[text.0 as usize..text.1 as usize];
            let baseline = baseline_of(frame, at.1 + oy, &m, m.ascent + m.descent);
            frame.text(font, (at.0 + ox, baseline), s, color, clip);
        }
        Cmd::Icon { name, rect, color } => {
            // Snap to physical pixels: sharper lines and one shared mask per icon.
            let scale = frame.scale();
            let snap = |v: f32| round_half_up(v * scale) / scale;
            let rect = Rect::new(snap(rect.x + ox), snap(rect.y + oy), rect.w, rect.h);
            let shapes = Shapes::of(name, rect);
            frame.stroke(shapes.as_slice(), shapes.width(), color, clip);
        }
        Cmd::Path { index, .. } => {
            if let Some(draw) = replay_path {
                draw(paths, index, frame, (ox, oy), clip);
            }
        }
    }
}

/// Returns the selection's x spans in a line, at most [`SPANS`]; the rest are not drawn.
pub(crate) fn spans(
    frame: &mut Frame<'_>,
    face: Font,
    s: &str,
    dir: Direction,
    range: std::ops::Range<usize>,
) -> ([(f32, f32); SPANS], usize) {
    let mut bands = [(0.0, 0.0); SPANS];
    let mut n = 0;
    frame.selection_spans(face, s, dir, range, |x1, x2| {
        if n < SPANS {
            bands[n] = (x1, x2);
            n += 1;
        }
    });
    (bands, n)
}

/// More direction changes in one line are very rare.
const SPANS: usize = 16;

/// Returns the baseline of text in a line box `line` tall that starts at `top`, on a physical
/// pixel; see [`baseline_in`].
///
/// A whole logical pixel would be sharp too, but on a dense screen it moves the text up or down
/// by half a pixel depending on where the box happens to start, and off the icon beside it.
pub(crate) fn baseline_of(frame: &Frame<'_>, top: f32, m: &cpui_render::Metrics, line: f32) -> f32 {
    let scale = frame.scale();
    round_half_up((top + baseline_in(m, line)) * scale) / scale
}

/// Rounds a position in physical pixels half up, as the renderer does: halves rounded away from
/// zero would put content one pixel off after it scrolls across the window's top or left edge.
pub(crate) fn round_half_up(v: f32) -> f32 {
    let floor = v.floor();
    if v - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// Physical pixel edges `(x0, y0, x1, y1)`.
pub(crate) type Pixels = (i32, i32, i32, i32);

/// The physical pixels `rect` fills, each edge rounded as the renderer rounds them.
pub(crate) fn pixels(rect: Rect, scale: f32) -> Pixels {
    let edge = |v: f32| round_half_up(v * scale) as i32;
    (
        edge(rect.x),
        edge(rect.y),
        edge(rect.right()),
        edge(rect.bottom()),
    )
}

/// The physical pixels a clip `rect` keeps: those it covers even in part, as the renderer clips.
pub(crate) fn clip_pixels(rect: Rect, scale: f32) -> Pixels {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return (0, 0, 0, 0);
    }
    let (x0, y0) = ((rect.x * scale).floor(), (rect.y * scale).floor());
    let (x1, y1) = (
        (rect.right() * scale).ceil(),
        (rect.bottom() * scale).ceil(),
    );
    (x0 as i32, y0 as i32, x1 as i32, y1 as i32)
}

/// Returns where the baseline lies in a line box `line` tall, from its top: where the capital
/// letters are in the middle of the box.
///
/// The middle of ascent and descent is not the middle of what is seen: fonts leave more room
/// above capitals than below the baseline, each by its own amount, so text would sit low and
/// beside an icon or a checkbox look off by a pixel. Han characters land in the middle too.
pub(crate) fn baseline_in(m: &cpui_render::Metrics, line: f32) -> f32 {
    match m.cap_height > 0.0 {
        true => (line + m.cap_height) / 2.0,
        // A font without capitals: the middle of its ascent and descent.
        false => (line - m.ascent - m.descent) / 2.0 + m.ascent,
    }
}
