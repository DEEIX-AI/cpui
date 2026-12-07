//! CPU rasterizer for parsed [`Svg`] documents.

use zeno::{Command, Origin, Vector};

use crate::draw::canvas::{Canvas, IRect, blend_alpha, div255};
use crate::geometry::pixel;
use crate::gradient::{ColorStop, Fine, dither, ramp};
use crate::svg::color::{Paint, parse_color, parse_paint, parse_url_ref};
use crate::svg::path::{
    commands_bbox, ellipse_commands, line_commands, parse_path_data, poly_commands, rect_commands,
};
use crate::svg::transform::{
    Matrix, PreserveAspectRatio, parse_preserve_aspect_ratio, parse_transform, view_box_transform,
};
use crate::svg::xml::{CssSelector, XmlElement, XmlNode, parse_declarations};
use crate::svg::{
    MAX_RGBA_BYTES, Svg, SvgError, parse_length, parse_unit_interval, parse_view_box,
};
use crate::{
    Color, FillRule, FontSpec, FontWeight, GenericFamily, LineCap, LineJoin, OutlineFont,
    OutlineFonts, Rect,
};

/// Maximum nested `<use>` / gradient `href` resolution depth to block reference cycles.
const MAX_REF_DEPTH: usize = 16;

/// Maximum coordinate accepted by `zeno` fixed-point rasterization.
const MAX_COORD: f32 = 8_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextAnchor {
    Start,
    Middle,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Baseline {
    Auto,
    Middle,
    Hanging,
}

#[derive(Debug, Clone)]
struct StyleState {
    fill: Paint,
    fill_opacity: f32,
    fill_rule: FillRule,
    stroke: Paint,
    stroke_opacity: f32,
    stroke_width: f32,
    stroke_linecap: LineCap,
    stroke_linejoin: LineJoin,
    stroke_miterlimit: f32,
    stroke_dasharray: Vec<f32>,
    stroke_dashoffset: f32,
    non_scaling_stroke: bool,
    color: Color,
    visible: bool,
    font_family: String,
    font_size: f32,
    font_weight: FontWeight,
    font_italic: bool,
    text_anchor: TextAnchor,
    dominant_baseline: Baseline,
    letter_spacing: f32,
}

impl StyleState {
    fn root(current_color: Color) -> StyleState {
        StyleState {
            fill: Paint::Color(Color::hex(0)),
            fill_opacity: 1.0,
            fill_rule: FillRule::NonZero,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
            stroke_linecap: LineCap::Butt,
            stroke_linejoin: LineJoin::Miter,
            stroke_miterlimit: 4.0,
            stroke_dasharray: Vec::new(),
            stroke_dashoffset: 0.0,
            non_scaling_stroke: false,
            color: current_color,
            visible: true,
            font_family: "sans-serif".into(),
            font_size: 16.0,
            font_weight: FontWeight::NORMAL,
            font_italic: false,
            text_anchor: TextAnchor::Start,
            dominant_baseline: Baseline::Auto,
            letter_spacing: 0.0,
        }
    }
}

/// Non-inherited per-element properties resolved alongside [`StyleState`].
struct LocalProps {
    opacity: f32,
    display_none: bool,
    clip_path: Option<String>,
}

impl Default for LocalProps {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            display_none: false,
            clip_path: None,
        }
    }
}

struct Context<'a> {
    svg: &'a Svg,
    fonts: Option<&'a OutlineFonts>,
    width: usize,
    height: usize,
    zeno: zeno::Scratch,
    mask: Vec<u8>,
    ramp: Vec<Fine>,
}

/// Rasterizes `svg` to `width × height` straight 8-bit RGBA pixels.
pub(crate) fn rasterize(
    svg: &Svg,
    width: u32,
    height: u32,
    current_color: Color,
    fonts: Option<&OutlineFonts>,
) -> Result<Vec<u8>, SvgError> {
    if width == 0 || height == 0 {
        return Err(SvgError::new("output dimensions must be non-zero"));
    }
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| SvgError::new("output image is too large"))?;
    if bytes > MAX_RGBA_BYTES {
        return Err(SvgError::new("output image exceeds 256 MB limit"));
    }

    let (w, h) = (width as usize, height as usize);
    let mut pixels = vec![0u32; w * h];
    let mut ctx = Context {
        svg,
        fonts,
        width: w,
        height: h,
        zeno: zeno::Scratch::new(),
        mask: Vec::new(),
        ramp: Vec::with_capacity(crate::gradient::RAMP),
    };

    let (vw, vh) = match svg.view_box {
        Some(vb) if vb.w > 0.0 && vb.h > 0.0 => (vb.w, vb.h),
        _ => svg.size,
    };
    let root_ctm = match svg.view_box {
        Some(vb) if vb.w > 0.0 && vb.h > 0.0 => view_box_transform(
            vb,
            Rect::new(0.0, 0.0, width as f32, height as f32),
            svg.aspect,
        ),
        _ => Matrix::scale(width as f32 / svg.size.0, height as f32 / svg.size.1),
    };

    let parent_style = StyleState::root(current_color);
    let (root_style, root_local) = resolve_style(svg, &svg.root, &parent_style, (vw, vh));
    if !root_local.display_none && root_local.opacity > 0.0 {
        let root_ctm = apply_element_transform(&svg.root, root_ctm);
        if root_local.opacity < 1.0 {
            let mut sub = vec![0u32; w * h];
            render_children(
                &mut ctx,
                &mut sub,
                &svg.root.children,
                &root_style,
                root_ctm,
                (vw, vh),
                None,
                0,
            );
            composite_layer(&mut pixels, &sub, root_local.opacity);
        } else {
            render_children(
                &mut ctx,
                &mut pixels,
                &svg.root.children,
                &root_style,
                root_ctm,
                (vw, vh),
                None,
                0,
            );
        }
    }

    Ok(unpremultiply_to_rgba(&pixels))
}

#[allow(clippy::too_many_arguments)]
fn render_children(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    children: &[XmlNode],
    parent_style: &StyleState,
    ctm: Matrix,
    viewport: (f32, f32),
    clip: Option<&[u8]>,
    ref_depth: usize,
) {
    for node in children {
        if let XmlNode::Element(elem) = node {
            render_element(
                ctx,
                pixels,
                elem,
                parent_style,
                ctm,
                viewport,
                clip,
                ref_depth,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_element(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    elem: &XmlElement,
    parent_style: &StyleState,
    parent_ctm: Matrix,
    viewport: (f32, f32),
    parent_clip: Option<&[u8]>,
    ref_depth: usize,
) {
    // Non-rendered definition and metadata elements.
    if matches!(
        elem.tag.as_str(),
        "defs"
            | "symbol"
            | "clipPath"
            | "linearGradient"
            | "radialGradient"
            | "style"
            | "title"
            | "desc"
            | "metadata"
            | "mask"
            | "filter"
            | "pattern"
            | "marker"
            | "namedview"
    ) {
        return;
    }

    let (style, local) = resolve_style(ctx.svg, elem, parent_style, viewport);
    if local.display_none || local.opacity <= 0.0 {
        return;
    }

    let ctm = apply_element_transform(elem, parent_ctm);

    // Build shape commands upfront for leaf geometry so objectBoundingBox clipPaths can query
    // the shape's bounds.
    let shape_cmds = match elem.tag.as_str() {
        "path" => Some(elem.attr("d").map_or_else(Vec::new, parse_path_data)),
        "rect" => Some(build_rect(elem, viewport, style.font_size)),
        "circle" => Some(build_circle(elem, viewport, style.font_size)),
        "ellipse" => Some(build_ellipse(elem, viewport, style.font_size)),
        "line" => Some(build_line(elem, viewport, style.font_size)),
        "polyline" => Some(elem.attr("points").map_or_else(Vec::new, |p| poly_commands(p, false))),
        "polygon" => Some(elem.attr("points").map_or_else(Vec::new, |p| poly_commands(p, true))),
        _ => None,
    };

    let text_runs = if elem.tag == "text" {
        Some(build_text_runs(ctx, elem, &style, viewport))
    } else {
        None
    };

    let own_bbox = shape_cmds.as_deref().and_then(commands_bbox).or_else(|| {
        text_runs.as_deref().and_then(|runs| {
            let mut combined: Option<Rect> = None;
            for (cmds, _) in runs {
                if let Some(b) = commands_bbox(cmds) {
                    combined = Some(match combined {
                        None => b,
                        Some(a) => {
                            let x0 = a.x.min(b.x);
                            let y0 = a.y.min(b.y);
                            let x1 = (a.x + a.w).max(b.x + b.w);
                            let y1 = (a.y + a.h).max(b.y + b.h);
                            Rect::new(x0, y0, x1 - x0, y1 - y0)
                        }
                    });
                }
            }
            combined
        })
    });
    let local_clip = local
        .clip_path
        .as_deref()
        .and_then(|id| build_clip_mask(ctx, id, ctm, own_bbox, viewport, parent_clip, ref_depth));
    let active_clip = local_clip.as_deref().or(parent_clip);

    let is_container = matches!(
        elem.tag.as_str(),
        "g" | "a" | "svg" | "use" | "switch" | "text"
    );
    let needs_layer = local.opacity < 1.0
        && (is_container
            || (has_paint(&style.fill) && has_paint(&style.stroke) && style.stroke_width > 0.0));

    if needs_layer {
        let mut sub = vec![0u32; ctx.width * ctx.height];
        render_element_body(
            ctx,
            &mut sub,
            elem,
            &style,
            1.0,
            ctm,
            viewport,
            active_clip,
            shape_cmds.as_deref(),
            text_runs.as_deref(),
            own_bbox,
            ref_depth,
        );
        composite_layer(pixels, &sub, local.opacity);
    } else {
        render_element_body(
            ctx,
            pixels,
            elem,
            &style,
            local.opacity,
            ctm,
            viewport,
            active_clip,
            shape_cmds.as_deref(),
            text_runs.as_deref(),
            own_bbox,
            ref_depth,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_element_body(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    elem: &XmlElement,
    style: &StyleState,
    opacity_mul: f32,
    ctm: Matrix,
    viewport: (f32, f32),
    clip: Option<&[u8]>,
    shape_cmds: Option<&[Command]>,
    text_runs: Option<&[(Vec<Command>, StyleState)]>,
    own_bbox: Option<Rect>,
    ref_depth: usize,
) {
    if let Some(runs) = text_runs {
        if style.visible {
            for (cmds, run_style) in runs {
                if run_style.visible && !cmds.is_empty() {
                    let bbox = commands_bbox(cmds).or(own_bbox);
                    paint_commands(ctx, pixels, cmds, bbox, run_style, opacity_mul, ctm, clip);
                }
            }
        }
        return;
    }
    if let Some(cmds) = shape_cmds {
        if style.visible && !cmds.is_empty() {
            paint_commands(ctx, pixels, cmds, own_bbox, style, opacity_mul, ctm, clip);
        }
        return;
    }

    match elem.tag.as_str() {
        "g" | "a" | "switch" => {
            render_children(
                ctx,
                pixels,
                &elem.children,
                style,
                ctm,
                viewport,
                clip,
                ref_depth,
            );
        }
        "svg" => {
            let x = elem
                .attr("x")
                .and_then(|v| parse_length(v, viewport.0, style.font_size))
                .unwrap_or(0.0);
            let y = elem
                .attr("y")
                .and_then(|v| parse_length(v, viewport.1, style.font_size))
                .unwrap_or(0.0);
            let w = elem
                .attr("width")
                .and_then(|v| parse_length(v, viewport.0, style.font_size))
                .unwrap_or(viewport.0);
            let h = elem
                .attr("height")
                .and_then(|v| parse_length(v, viewport.1, style.font_size))
                .unwrap_or(viewport.1);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let aspect = elem
                .attr("preserveAspectRatio")
                .map_or_else(PreserveAspectRatio::default, parse_preserve_aspect_ratio);
            let (inner_ctm, inner_vp) = match elem.attr("viewBox").and_then(parse_view_box) {
                Some(vb) if vb.w > 0.0 && vb.h > 0.0 => (
                    ctm.mul(view_box_transform(vb, Rect::new(x, y, w, h), aspect)),
                    (vb.w, vb.h),
                ),
                _ => (ctm.mul(Matrix::translate(x, y)), (w, h)),
            };
            render_children(
                ctx,
                pixels,
                &elem.children,
                style,
                inner_ctm,
                inner_vp,
                clip,
                ref_depth,
            );
        }
        "use" => {
            if ref_depth >= MAX_REF_DEPTH {
                return;
            }
            let Some(href) = elem.attr("href") else {
                return;
            };
            let Some(id) = href.trim().strip_prefix('#') else {
                return;
            };
            let Some(target) = ctx.svg.ids.get(id) else {
                return;
            };
            let x = elem
                .attr("x")
                .and_then(|v| parse_length(v, viewport.0, style.font_size))
                .unwrap_or(0.0);
            let y = elem
                .attr("y")
                .and_then(|v| parse_length(v, viewport.1, style.font_size))
                .unwrap_or(0.0);
            let use_ctm = if x != 0.0 || y != 0.0 {
                ctm.mul(Matrix::translate(x, y))
            } else {
                ctm
            };

            if target.tag == "symbol" {
                let w = elem
                    .attr("width")
                    .and_then(|v| parse_length(v, viewport.0, style.font_size))
                    .or_else(|| {
                        target
                            .attr("width")
                            .and_then(|v| parse_length(v, viewport.0, style.font_size))
                    });
                let h = elem
                    .attr("height")
                    .and_then(|v| parse_length(v, viewport.1, style.font_size))
                    .or_else(|| {
                        target
                            .attr("height")
                            .and_then(|v| parse_length(v, viewport.1, style.font_size))
                    });
                let aspect = target
                    .attr("preserveAspectRatio")
                    .map_or_else(PreserveAspectRatio::default, parse_preserve_aspect_ratio);
                let (sym_ctm, sym_vp) = match target.attr("viewBox").and_then(parse_view_box) {
                    Some(vb) if vb.w > 0.0 && vb.h > 0.0 => {
                        let tw = w.unwrap_or(vb.w);
                        let th = h.unwrap_or(vb.h);
                        if tw <= 0.0 || th <= 0.0 {
                            return;
                        }
                        (
                            use_ctm.mul(view_box_transform(
                                vb,
                                Rect::new(0.0, 0.0, tw, th),
                                aspect,
                            )),
                            (vb.w, vb.h),
                        )
                    }
                    _ => (use_ctm, (w.unwrap_or(viewport.0), h.unwrap_or(viewport.1))),
                };
                let (sym_style, sym_local) = resolve_style(ctx.svg, target, style, sym_vp);
                if !sym_local.display_none && sym_local.opacity > 0.0 {
                    render_children(
                        ctx,
                        pixels,
                        &target.children,
                        &sym_style,
                        sym_ctm,
                        sym_vp,
                        clip,
                        ref_depth + 1,
                    );
                }
            } else {
                render_element(
                    ctx,
                    pixels,
                    target,
                    style,
                    use_ctm,
                    viewport,
                    clip,
                    ref_depth + 1,
                );
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_commands(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    cmds: &[Command],
    bbox: Option<Rect>,
    style: &StyleState,
    opacity_mul: f32,
    ctm: Matrix,
    clip: Option<&[u8]>,
) {
    // Fill first, then stroke (SVG painter's model).
    let fill_alpha = (style.fill_opacity * opacity_mul).clamp(0.0, 1.0);
    if has_paint(&style.fill) && fill_alpha > 0.0 {
        let zstyle = zeno::Style::Fill(style.fill_rule.to_zeno());
        paint_single(
            ctx,
            pixels,
            cmds,
            bbox,
            zstyle,
            &style.fill,
            fill_alpha,
            style.color,
            ctm,
            clip,
        );
    }

    let stroke_alpha = (style.stroke_opacity * opacity_mul).clamp(0.0, 1.0);
    if has_paint(&style.stroke) && stroke_alpha > 0.0 && style.stroke_width > 0.0 {
        let mut zstroke = zeno::Stroke::new(style.stroke_width);
        zstroke.scale(!style.non_scaling_stroke);
        zstroke.cap(style.stroke_linecap.to_zeno());
        zstroke.join(style.stroke_linejoin.to_zeno());
        zstroke.miter_limit(style.stroke_miterlimit);
        if !style.stroke_dasharray.is_empty() {
            zstroke.dash(&style.stroke_dasharray, style.stroke_dashoffset);
        }
        paint_single(
            ctx,
            pixels,
            cmds,
            bbox,
            zeno::Style::Stroke(zstroke),
            &style.stroke,
            stroke_alpha,
            style.color,
            ctm,
            clip,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_single(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    cmds: &[Command],
    bbox: Option<Rect>,
    zstyle: zeno::Style<'_>,
    paint: &Paint,
    alpha_mul: f32,
    current_color: Color,
    ctm: Matrix,
    clip: Option<&[u8]>,
) {
    let transform = ctm.to_zeno();
    let bounds = ctx.zeno.bounds(cmds, zstyle, Some(transform));
    if ![bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
    {
        return;
    }
    let full = IRect::new(0, 0, ctx.width as i32, ctx.height as i32);
    let area = IRect {
        x0: pixel(bounds.min.x.floor()),
        y0: pixel(bounds.min.y.floor()),
        x1: pixel(bounds.max.x.ceil()),
        y1: pixel(bounds.max.y.ceil()),
    }
    .intersect(full);
    if area.is_empty() {
        return;
    }

    let (w, h) = (area.width(), area.height());
    let len = w * h;
    if ctx.mask.len() < len {
        ctx.mask.resize(len, 0);
    }
    ctx.mask[..len].fill(0);
    zeno::Mask::with_scratch(cmds, &mut ctx.zeno)
        .style(zstyle)
        .transform(Some(transform))
        .origin(Origin::TopLeft)
        .size(w as u32, h as u32)
        .offset(Vector::new(-area.x0 as f32, -area.y0 as f32))
        .render_into(&mut ctx.mask[..len], Some(w));

    if let Some(clip_mask) = clip {
        for y in area.y0..area.y1 {
            let dst_off = (y - area.y0) as usize * w;
            let clip_off = y as usize * ctx.width + area.x0 as usize;
            for col in 0..w {
                let m = u32::from(ctx.mask[dst_off + col]);
                let c = u32::from(clip_mask[clip_off + col]);
                ctx.mask[dst_off + col] = div255(m * c) as u8;
            }
        }
    }

    match paint {
        Paint::None => {}
        Paint::CurrentColor => {
            let color = current_color.alpha((current_color.a * alpha_mul).clamp(0.0, 1.0));
            let mut canvas = Canvas::new(pixels, ctx.width, ctx.height, ctx.width);
            canvas.alpha = true;
            canvas.coverage(area, &ctx.mask[..len], color.argb(), area);
        }
        Paint::Color(c) => {
            let color = c.alpha((c.a * alpha_mul).clamp(0.0, 1.0));
            let mut canvas = Canvas::new(pixels, ctx.width, ctx.height, ctx.width);
            canvas.alpha = true;
            canvas.coverage(area, &ctx.mask[..len], color.argb(), area);
        }
        Paint::Url(id, fallback) => {
            if let Some(grad) = resolve_gradient(ctx.svg, id, current_color, 0) {
                paint_gradient_mask(ctx, pixels, area, &grad, bbox, alpha_mul, ctm);
            } else if let Some(fb) = fallback {
                paint_single(
                    ctx,
                    pixels,
                    cmds,
                    bbox,
                    zstyle,
                    fb,
                    alpha_mul,
                    current_color,
                    ctm,
                    clip,
                );
            }
        }
    }
}

/// Builds a `<clipPath>` 8-bit coverage mask, intersected with `parent_clip` if present.
fn build_clip_mask(
    ctx: &mut Context<'_>,
    id: &str,
    ctm: Matrix,
    target_bbox: Option<Rect>,
    viewport: (f32, f32),
    parent_clip: Option<&[u8]>,
    ref_depth: usize,
) -> Option<Vec<u8>> {
    let elem = ctx.svg.ids.get(id)?;
    if elem.tag != "clipPath" {
        return None;
    }
    let obj_bbox = elem.attr("clipPathUnits") == Some("objectBoundingBox");
    let base_ctm = if obj_bbox {
        let bbox = target_bbox?;
        ctm.mul(Matrix::translate(bbox.x, bbox.y)).mul(Matrix::scale(bbox.w, bbox.h))
    } else {
        ctm
    };
    let clip_ctm = apply_element_transform(elem, base_ctm);

    let mut mask = vec![0u8; ctx.width * ctx.height];
    let full = IRect::new(0, 0, ctx.width as i32, ctx.height as i32);
    let base_style = StyleState::root(Color::hex(0));
    rasterize_clip_children(
        ctx,
        &mut mask,
        &elem.children,
        &base_style,
        clip_ctm,
        viewport,
        full,
        ref_depth,
    );

    if let Some(parent) = parent_clip {
        for (dst, &src) in mask.iter_mut().zip(parent.iter()) {
            *dst = div255(u32::from(*dst) * u32::from(src)) as u8;
        }
    }
    Some(mask)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_clip_children(
    ctx: &mut Context<'_>,
    out_mask: &mut [u8],
    children: &[XmlNode],
    parent_style: &StyleState,
    ctm: Matrix,
    viewport: (f32, f32),
    full: IRect,
    ref_depth: usize,
) {
    for node in children {
        let XmlNode::Element(el) = node else {
            continue;
        };
        let (style, local) = resolve_style(ctx.svg, el, parent_style, viewport);
        if local.display_none || !style.visible {
            continue;
        }
        let child_ctm = apply_element_transform(el, ctm);
        if el.tag == "use" {
            if ref_depth < MAX_REF_DEPTH
                && let Some(id) = el.attr("href").and_then(|h| h.trim().strip_prefix('#'))
                && let Some(target) = ctx.svg.ids.get(id)
            {
                let x = el
                    .attr("x")
                    .and_then(|v| parse_length(v, viewport.0, style.font_size))
                    .unwrap_or(0.0);
                let y = el
                    .attr("y")
                    .and_then(|v| parse_length(v, viewport.1, style.font_size))
                    .unwrap_or(0.0);
                let use_ctm = child_ctm.mul(Matrix::translate(x, y));
                rasterize_clip_children(
                    ctx,
                    out_mask,
                    &[XmlNode::Element(target.clone())],
                    &style,
                    use_ctm,
                    viewport,
                    full,
                    ref_depth + 1,
                );
            }
            continue;
        }
        let cmds = match el.tag.as_str() {
            "path" => el.attr("d").map_or_else(Vec::new, parse_path_data),
            "rect" => build_rect(el, viewport, style.font_size),
            "circle" => build_circle(el, viewport, style.font_size),
            "ellipse" => build_ellipse(el, viewport, style.font_size),
            "line" => build_line(el, viewport, style.font_size),
            "polyline" => el.attr("points").map_or_else(Vec::new, |p| poly_commands(p, false)),
            "polygon" => el.attr("points").map_or_else(Vec::new, |p| poly_commands(p, true)),
            "text" => build_text_commands(ctx, el, &style, viewport),
            _ => continue,
        };
        if cmds.is_empty() {
            continue;
        }
        let rule = el.attr("clip-rule").and_then(parse_fill_rule).unwrap_or(style.fill_rule);
        let zstyle = zeno::Style::Fill(rule.to_zeno());
        let transform = child_ctm.to_zeno();
        let bounds = ctx.zeno.bounds(&cmds, zstyle, Some(transform));
        if ![bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
        {
            continue;
        }
        let area = IRect {
            x0: pixel(bounds.min.x.floor()),
            y0: pixel(bounds.min.y.floor()),
            x1: pixel(bounds.max.x.ceil()),
            y1: pixel(bounds.max.y.ceil()),
        }
        .intersect(full);
        if area.is_empty() {
            continue;
        }
        let (w, h) = (area.width(), area.height());
        let len = w * h;
        if ctx.mask.len() < len {
            ctx.mask.resize(len, 0);
        }
        ctx.mask[..len].fill(0);
        zeno::Mask::with_scratch(&cmds, &mut ctx.zeno)
            .style(zstyle)
            .transform(Some(transform))
            .origin(Origin::TopLeft)
            .size(w as u32, h as u32)
            .offset(Vector::new(-area.x0 as f32, -area.y0 as f32))
            .render_into(&mut ctx.mask[..len], Some(w));
        for y in area.y0..area.y1 {
            let src_off = (y - area.y0) as usize * w;
            let dst_off = y as usize * ctx.width + area.x0 as usize;
            for col in 0..w {
                let d = &mut out_mask[dst_off + col];
                *d = (*d).max(ctx.mask[src_off + col]);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spread {
    Pad,
    Reflect,
    Repeat,
}

#[derive(Debug, Clone)]
enum GradientKind {
    Linear {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    Radial {
        cx: f32,
        cy: f32,
        r: f32,
        fx: f32,
        fy: f32,
    },
}

#[derive(Debug, Clone)]
struct ResolvedGradient {
    kind: GradientKind,
    object_bbox: bool,
    transform: Matrix,
    spread: Spread,
    stops: Vec<ColorStop>,
}

fn resolve_gradient(
    svg: &Svg,
    id: &str,
    current_color: Color,
    depth: usize,
) -> Option<ResolvedGradient> {
    if depth >= MAX_REF_DEPTH {
        return None;
    }
    let elem = svg.ids.get(id)?;
    let is_linear = elem.tag == "linearGradient";
    let is_radial = elem.tag == "radialGradient";
    if !is_linear && !is_radial {
        return None;
    }

    let inherited = elem
        .attr("href")
        .and_then(|h| h.trim().strip_prefix('#'))
        .and_then(|parent_id| resolve_gradient(svg, parent_id, current_color, depth + 1));

    let object_bbox = match elem.attr("gradientUnits") {
        Some("userSpaceOnUse") => false,
        Some("objectBoundingBox") => true,
        _ => inherited.as_ref().is_none_or(|g| g.object_bbox),
    };
    let spread = match elem.attr("spreadMethod") {
        Some("reflect") => Spread::Reflect,
        Some("repeat") => Spread::Repeat,
        Some("pad") => Spread::Pad,
        _ => inherited.as_ref().map_or(Spread::Pad, |g| g.spread),
    };
    let transform = match elem.attr("gradientTransform") {
        Some(t) => parse_transform(t),
        None => inherited.as_ref().map_or(Matrix::IDENTITY, |g| g.transform),
    };

    let mut stops = Vec::new();
    for child in &elem.children {
        if let XmlNode::Element(stop) = child
            && stop.tag == "stop"
        {
            stops.push(parse_stop(stop, current_color));
        }
    }
    if stops.is_empty()
        && let Some(parent) = &inherited
    {
        stops = parent.stops.clone();
    }

    let coord = |attr: &str, default: f32| -> f32 {
        elem.attr(attr)
            .and_then(|v| {
                if object_bbox {
                    parse_unit_or_number(v)
                } else {
                    parse_length(v, 100.0, 16.0)
                }
            })
            .unwrap_or(default)
    };

    let kind = if is_linear {
        let (dx1, dy1, dx2, dy2) = match inherited.as_ref().map(|g| &g.kind) {
            Some(GradientKind::Linear { x1, y1, x2, y2 }) => (*x1, *y1, *x2, *y2),
            _ => (0.0, 0.0, 1.0, 0.0),
        };
        GradientKind::Linear {
            x1: coord("x1", dx1),
            y1: coord("y1", dy1),
            x2: coord("x2", dx2),
            y2: coord("y2", dy2),
        }
    } else {
        let (dcx, dcy, dr, dfx, dfy) = match inherited.as_ref().map(|g| &g.kind) {
            Some(GradientKind::Radial { cx, cy, r, fx, fy }) => (*cx, *cy, *r, *fx, *fy),
            _ => (0.5, 0.5, 0.5, 0.5, 0.5),
        };
        let cx = coord("cx", dcx);
        let cy = coord("cy", dcy);
        let r = coord("r", dr);
        let fx = if elem.attr("fx").is_some() {
            coord("fx", cx)
        } else if elem.attr("cx").is_some() {
            cx
        } else {
            dfx
        };
        let fy = if elem.attr("fy").is_some() {
            coord("fy", cy)
        } else if elem.attr("cy").is_some() {
            cy
        } else {
            dfy
        };
        GradientKind::Radial { cx, cy, r, fx, fy }
    };

    Some(ResolvedGradient {
        kind,
        object_bbox,
        transform,
        spread,
        stops,
    })
}

fn parse_unit_or_number(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(pct) = s.strip_suffix('%') {
        let v = pct.trim().parse::<f32>().ok()?;
        return v.is_finite().then_some(v / 100.0);
    }
    let v = s.parse::<f32>().ok()?;
    v.is_finite().then_some(v)
}

fn parse_stop(stop: &XmlElement, current_color: Color) -> ColorStop {
    let offset = stop.attr("offset").and_then(parse_unit_interval).unwrap_or(0.0);
    let mut color = Color::hex(0);
    let mut opacity = 1.0f32;
    let apply_kv = |k: &str, v: &str, color: &mut Color, opacity: &mut f32| match k {
        "stop-color" => {
            if v.trim().eq_ignore_ascii_case("currentcolor") {
                *color = current_color;
            } else if let Some(c) = parse_color(v) {
                *color = c;
            }
        }
        "stop-opacity" => {
            if let Some(o) = parse_unit_interval(v) {
                *opacity = o;
            }
        }
        _ => {}
    };
    for (k, v) in &stop.attrs {
        apply_kv(k, v, &mut color, &mut opacity);
    }
    if let Some(style) = stop.attr("style") {
        for (k, v) in parse_declarations(style) {
            apply_kv(&k, &v, &mut color, &mut opacity);
        }
    }
    ColorStop::new(color.alpha((color.a * opacity).clamp(0.0, 1.0)), offset)
}

#[allow(clippy::too_many_arguments)]
fn paint_gradient_mask(
    ctx: &mut Context<'_>,
    pixels: &mut [u32],
    area: IRect,
    grad: &ResolvedGradient,
    bbox: Option<Rect>,
    alpha_mul: f32,
    ctm: Matrix,
) {
    if grad.stops.is_empty() {
        return;
    }
    ramp(
        &grad.stops,
        |c| c.alpha((c.a * alpha_mul).clamp(0.0, 1.0)),
        &mut ctx.ramp,
    );

    let grad_to_device = if grad.object_bbox {
        let Some(b) = bbox.filter(|b| b.w > 0.0 && b.h > 0.0) else {
            return;
        };
        ctm.mul(Matrix::translate(b.x, b.y))
            .mul(Matrix::scale(b.w, b.h))
            .mul(grad.transform)
    } else {
        ctm.mul(grad.transform)
    };
    let Some(device_to_grad) = grad_to_device.invert() else {
        return;
    };

    let w = area.width();
    let last_idx = ctx.ramp.len() - 1;
    let spread = |t: f32| -> f32 {
        match grad.spread {
            Spread::Pad => t.clamp(0.0, 1.0),
            Spread::Repeat => t.rem_euclid(1.0),
            Spread::Reflect => {
                let m = t.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
        }
    };

    for y in area.y0..area.y1 {
        let py = y as f32 + 0.5;
        let mask_off = (y - area.y0) as usize * w;
        let row_off = y as usize * ctx.width;
        for col in 0..w {
            let cov = u32::from(ctx.mask[mask_off + col]);
            if cov == 0 {
                continue;
            }
            let x = area.x0 + col as i32;
            let px = x as f32 + 0.5;
            let (gx, gy) = device_to_grad.map_point(px, py);
            let t = match grad.kind {
                GradientKind::Linear { x1, y1, x2, y2 } => {
                    let (dx, dy) = (x2 - x1, y2 - y1);
                    let len2 = dx * dx + dy * dy;
                    if len2 <= 1e-12 {
                        1.0
                    } else {
                        ((gx - x1) * dx + (gy - y1) * dy) / len2
                    }
                }
                GradientKind::Radial { cx, cy, r, fx, fy } => radial_t(gx, gy, cx, cy, r, fx, fy),
            };
            let idx = (spread(t) * last_idx as f32 + 0.5).clamp(0.0, last_idx as f32) as usize;
            let argb = dither(ctx.ramp[idx], x - area.x0, y - area.y0);
            let dst = &mut pixels[row_off + x as usize];
            *dst = blend_alpha(*dst, argb, cov);
        }
    }
}

/// Evaluates the normalized SVG radial gradient parameter `t` at `(gx, gy)`.
fn radial_t(gx: f32, gy: f32, cx: f32, cy: f32, r: f32, fx: f32, fy: f32) -> f32 {
    if r <= 1e-6 {
        return 1.0;
    }
    let (mut dfx, mut dfy) = (fx - cx, fy - cy);
    let f_dist = dfx.hypot(dfy);
    if f_dist <= 1e-6 {
        return (gx - cx).hypot(gy - cy) / r;
    }
    // Clamp focal point strictly inside the circle per SVG 1.1.
    let max_f = r * 0.999;
    if f_dist > max_f {
        let scale = max_f / f_dist;
        dfx *= scale;
        dfy *= scale;
    }
    let (fpx, fpy) = (cx + dfx, cy + dfy);
    let (dx, dy) = (gx - fpx, gy - fpy);
    let a = dx * dx + dy * dy;
    if a <= 1e-12 {
        return 0.0;
    }
    let b = 2.0 * (dx * dfx + dy * dfy);
    let c = dfx * dfx + dfy * dfy - r * r;
    let disc = (b * b - 4.0 * a * c).max(0.0).sqrt();
    // Positive root s > 0 where focal + s*(p - focal) lies on the outer circle; t = 1 / s.
    let s = (-b + disc) / (2.0 * a);
    if s > 1e-6 { 1.0 / s } else { 1.0 }
}

/// Builds vector outline commands per styled run for a `<text>` element and nested `<tspan>`s.
fn build_text_runs(
    ctx: &Context<'_>,
    elem: &XmlElement,
    style: &StyleState,
    viewport: (f32, f32),
) -> Vec<(Vec<Command>, StyleState)> {
    let Some(fonts) = ctx.fonts else {
        return Vec::new();
    };
    let mut pen_x = elem
        .attr("x")
        .and_then(|v| first_length(v, viewport.0, style.font_size))
        .unwrap_or(0.0);
    let mut pen_y = elem
        .attr("y")
        .and_then(|v| first_length(v, viewport.1, style.font_size))
        .unwrap_or(0.0);
    pen_x += elem
        .attr("dx")
        .and_then(|v| first_length(v, viewport.0, style.font_size))
        .unwrap_or(0.0);
    pen_y += elem
        .attr("dy")
        .and_then(|v| first_length(v, viewport.1, style.font_size))
        .unwrap_or(0.0);

    let mut runs = Vec::new();
    collect_text_runs(ctx.svg, elem, style, viewport, &mut runs);
    if runs.is_empty() {
        return Vec::new();
    }

    // Measure total advance of unpositioned runs for text-anchor alignment.
    let mut total_width = 0.0f32;
    for run in &runs {
        if run.x.is_some() {
            break;
        }
        let specs = parse_font_family(&run.style.font_family);
        let ofont = make_outline_font(&specs, run.style.font_weight, run.style.font_italic);
        total_width += run.dx;
        for ch in run.text.chars() {
            if let Some(g) = fonts.glyph(ofont, ch) {
                total_width += g.advance * run.style.font_size + run.style.letter_spacing;
            }
        }
    }

    let anchor_shift = match style.text_anchor {
        TextAnchor::Start => 0.0,
        TextAnchor::Middle => -total_width * 0.5,
        TextAnchor::End => -total_width,
    };
    pen_x += anchor_shift;

    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        if let Some(x) = run.x {
            pen_x = x;
        }
        if let Some(y) = run.y {
            pen_y = y;
        }
        pen_x += run.dx;
        pen_y += run.dy;
        let specs = parse_font_family(&run.style.font_family);
        let ofont = make_outline_font(&specs, run.style.font_weight, run.style.font_italic);
        let metrics = fonts.metrics(ofont);
        let baseline_shift = match run.style.dominant_baseline {
            Baseline::Auto => 0.0,
            Baseline::Middle => (metrics.ascent - metrics.descent) * 0.5 * run.style.font_size,
            Baseline::Hanging => metrics.ascent * run.style.font_size,
        };
        let y = pen_y + baseline_shift;
        let size = run.style.font_size;
        let mut cmds = Vec::new();
        for ch in run.text.chars() {
            let Some(glyph) = fonts.glyph(ofont, ch) else {
                continue;
            };
            let tr = Matrix::translate(pen_x, y).mul(Matrix::scale(size, size)).to_zeno();
            for cmd in glyph.outline.iter() {
                cmds.push(cmd.transform(&tr));
            }
            pen_x += glyph.advance * size + run.style.letter_spacing;
        }
        out.push((cmds, run.style));
    }
    out
}

/// Flattens `<text>` runs into a single command list (for `<clipPath>`).
fn build_text_commands(
    ctx: &Context<'_>,
    elem: &XmlElement,
    style: &StyleState,
    viewport: (f32, f32),
) -> Vec<Command> {
    build_text_runs(ctx, elem, style, viewport)
        .into_iter()
        .flat_map(|(cmds, _)| cmds)
        .collect()
}

struct TextRun {
    text: String,
    x: Option<f32>,
    y: Option<f32>,
    dx: f32,
    dy: f32,
    style: StyleState,
}

fn collect_text_runs(
    svg: &Svg,
    elem: &XmlElement,
    style: &StyleState,
    viewport: (f32, f32),
    out: &mut Vec<TextRun>,
) {
    for node in &elem.children {
        match node {
            XmlNode::Text(raw) => {
                let text = collapse_svg_whitespace(raw);
                if !text.is_empty() {
                    out.push(TextRun {
                        text,
                        x: None,
                        y: None,
                        dx: 0.0,
                        dy: 0.0,
                        style: style.clone(),
                    });
                }
            }
            XmlNode::Element(child) if child.tag == "tspan" => {
                let (child_style, local) = resolve_style(svg, child, style, viewport);
                if local.display_none || !child_style.visible {
                    continue;
                }
                let start = out.len();
                collect_text_runs(svg, child, &child_style, viewport, out);
                if let Some(first) = out.get_mut(start) {
                    first.x = child
                        .attr("x")
                        .and_then(|v| first_length(v, viewport.0, child_style.font_size));
                    first.y = child
                        .attr("y")
                        .and_then(|v| first_length(v, viewport.1, child_style.font_size));
                    first.dx = child
                        .attr("dx")
                        .and_then(|v| first_length(v, viewport.0, child_style.font_size))
                        .unwrap_or(0.0);
                    first.dy = child
                        .attr("dy")
                        .and_then(|v| first_length(v, viewport.1, child_style.font_size))
                        .unwrap_or(0.0);
                }
            }
            _ => {}
        }
    }
}

fn collapse_svg_whitespace(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_ws = false;
    for ch in raw.chars() {
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_string()
}

fn parse_font_family(raw: &str) -> Vec<FontSpec> {
    let mut specs = Vec::new();
    for entry in raw.split(',') {
        let name = entry.trim().trim_matches(['"', '\'']).trim();
        if name.is_empty() {
            continue;
        }
        let spec = match name.to_ascii_lowercase().as_str() {
            "sans-serif" | "system-ui" | "ui-sans-serif" | "cursive" | "fantasy" => {
                FontSpec::Generic(GenericFamily::SansSerif)
            }
            "serif" | "ui-serif" => FontSpec::Generic(GenericFamily::Serif),
            "monospace" | "ui-monospace" => FontSpec::Generic(GenericFamily::Monospace),
            _ => FontSpec::Name(name.into()),
        };
        specs.push(spec);
    }
    if specs.is_empty() {
        specs.push(FontSpec::Generic(GenericFamily::SansSerif));
    }
    specs
}

fn make_outline_font(specs: &[FontSpec], weight: FontWeight, italic: bool) -> OutlineFont<'_> {
    let mut font = OutlineFont::new(specs).weight(weight);
    if italic {
        font = font.italic();
    }
    font
}

fn first_length(raw: &str, ref_len: f32, font_size: f32) -> Option<f32> {
    let tok = raw
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .find(|s| !s.is_empty())?;
    parse_length(tok, ref_len, font_size)
}

fn build_rect(elem: &XmlElement, viewport: (f32, f32), font_size: f32) -> Vec<Command> {
    let x = elem
        .attr("x")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let y = elem
        .attr("y")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    let w = elem
        .attr("width")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let h = elem
        .attr("height")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    let rx_opt = elem.attr("rx").and_then(|v| parse_length(v, viewport.0, font_size));
    let ry_opt = elem.attr("ry").and_then(|v| parse_length(v, viewport.1, font_size));
    let (rx, ry) = match (rx_opt, ry_opt) {
        (Some(rx), Some(ry)) => (rx, ry),
        (Some(rx), None) => (rx, rx),
        (None, Some(ry)) => (ry, ry),
        (None, None) => (0.0, 0.0),
    };
    rect_commands(x, y, w, h, rx, ry)
}

fn build_circle(elem: &XmlElement, viewport: (f32, f32), font_size: f32) -> Vec<Command> {
    let cx = elem
        .attr("cx")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let cy = elem
        .attr("cy")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    let diag = (viewport.0.hypot(viewport.1)) * std::f32::consts::FRAC_1_SQRT_2;
    let r = elem.attr("r").and_then(|v| parse_length(v, diag, font_size)).unwrap_or(0.0);
    ellipse_commands(cx, cy, r, r)
}

fn build_ellipse(elem: &XmlElement, viewport: (f32, f32), font_size: f32) -> Vec<Command> {
    let cx = elem
        .attr("cx")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let cy = elem
        .attr("cy")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    let rx = elem
        .attr("rx")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let ry = elem
        .attr("ry")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    ellipse_commands(cx, cy, rx, ry)
}

fn build_line(elem: &XmlElement, viewport: (f32, f32), font_size: f32) -> Vec<Command> {
    let x1 = elem
        .attr("x1")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let y1 = elem
        .attr("y1")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    let x2 = elem
        .attr("x2")
        .and_then(|v| parse_length(v, viewport.0, font_size))
        .unwrap_or(0.0);
    let y2 = elem
        .attr("y2")
        .and_then(|v| parse_length(v, viewport.1, font_size))
        .unwrap_or(0.0);
    line_commands(x1, y1, x2, y2)
}

fn apply_element_transform(elem: &XmlElement, parent: Matrix) -> Matrix {
    match elem.attr("transform") {
        Some(t) => parent.mul(parse_transform(t)),
        None => parent,
    }
}

fn resolve_style(
    svg: &Svg,
    elem: &XmlElement,
    parent: &StyleState,
    viewport: (f32, f32),
) -> (StyleState, LocalProps) {
    let mut state = parent.clone();
    let mut local = LocalProps::default();
    let diag = viewport.0.hypot(viewport.1) * std::f32::consts::FRAC_1_SQRT_2;

    // 1. Stylesheet rules in specificity order: tag < .class < #id.
    if !svg.rules.is_empty() {
        let tag_lower = elem.tag.to_ascii_lowercase();
        let classes: Vec<&str> = elem
            .attr("class")
            .map(|c| c.split_ascii_whitespace().collect())
            .unwrap_or_default();
        let id = elem.attr("id");

        for specificity in 0..3 {
            for rule in &svg.rules {
                let matches = match (specificity, &rule.selector) {
                    (0, CssSelector::Tag(t)) => *t == tag_lower,
                    (1, CssSelector::Class(c)) => classes.iter().any(|cl| cl == c),
                    (2, CssSelector::Id(i)) => id == Some(i.as_str()),
                    _ => false,
                };
                if matches {
                    for (k, v) in &rule.declarations {
                        apply_property(k, v, &mut state, &mut local, diag);
                    }
                }
            }
        }
    }

    // 2. XML presentation attributes.
    for (k, v) in &elem.attrs {
        apply_property(k, v, &mut state, &mut local, diag);
    }

    // 3. Inline style="..." declarations (highest precedence).
    if let Some(inline) = elem.attr("style") {
        for (k, v) in parse_declarations(inline) {
            apply_property(&k, &v, &mut state, &mut local, diag);
        }
    }

    (state, local)
}

fn apply_property(key: &str, val: &str, state: &mut StyleState, local: &mut LocalProps, diag: f32) {
    let v = val.trim();
    if v.eq_ignore_ascii_case("inherit") {
        return;
    }
    match key {
        "fill" => {
            if let Some(paint) = parse_paint(v) {
                state.fill = paint;
            }
        }
        "fill-opacity" => {
            if let Some(o) = parse_unit_interval(v) {
                state.fill_opacity = o;
            }
        }
        "fill-rule" => {
            if let Some(rule) = parse_fill_rule(v) {
                state.fill_rule = rule;
            }
        }
        "stroke" => {
            if let Some(paint) = parse_paint(v) {
                state.stroke = paint;
            }
        }
        "stroke-opacity" => {
            if let Some(o) = parse_unit_interval(v) {
                state.stroke_opacity = o;
            }
        }
        "stroke-width" => {
            if let Some(w) = parse_length(v, diag, state.font_size) {
                state.stroke_width = w.max(0.0);
            }
        }
        "stroke-linecap" => {
            state.stroke_linecap = match v {
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => LineCap::Butt,
            };
        }
        "stroke-linejoin" => {
            state.stroke_linejoin = match v {
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => LineJoin::Miter,
            };
        }
        "stroke-miterlimit" => {
            if let Ok(m) = v.parse::<f32>()
                && m.is_finite()
                && m >= 1.0
            {
                state.stroke_miterlimit = m;
            }
        }
        "stroke-dasharray" => {
            if v.eq_ignore_ascii_case("none") {
                state.stroke_dasharray.clear();
            } else {
                let mut dashes: Vec<f32> = v
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|s| !s.is_empty())
                    .filter_map(|tok| parse_length(tok, diag, state.font_size))
                    .collect();
                if dashes.iter().all(|&d| d >= 0.0) && dashes.iter().any(|&d| d > 0.0) {
                    if dashes.len() % 2 == 1 {
                        let copy = dashes.clone();
                        dashes.extend(copy);
                    }
                    state.stroke_dasharray = dashes;
                }
            }
        }
        "stroke-dashoffset" => {
            if let Some(off) = parse_length(v, diag, state.font_size) {
                state.stroke_dashoffset = off;
            }
        }
        "vector-effect" => {
            state.non_scaling_stroke = v == "non-scaling-stroke";
        }
        "color" => {
            if let Some(c) = parse_color(v) {
                state.color = c;
            }
        }
        "opacity" => {
            if let Some(o) = parse_unit_interval(v) {
                local.opacity = o;
            }
        }
        "display" => {
            local.display_none = v.eq_ignore_ascii_case("none");
        }
        "visibility" => {
            state.visible = !matches!(v, "hidden" | "collapse");
        }
        "clip-path" => {
            if v.eq_ignore_ascii_case("none") {
                local.clip_path = None;
            } else if let Some((id, _)) = parse_url_ref(v) {
                local.clip_path = Some(id.to_string());
            }
        }
        "font-family" => {
            state.font_family = v.to_string();
        }
        "font-size" => {
            if let Some(sz) = parse_length(v, state.font_size, state.font_size)
                && sz > 0.0
            {
                state.font_size = sz;
            }
        }
        "font-weight" => {
            state.font_weight = match v {
                "normal" => FontWeight::NORMAL,
                "bold" | "bolder" => FontWeight::BOLD,
                "lighter" => FontWeight::LIGHT,
                _ => v.parse::<u16>().map_or(state.font_weight, |w| FontWeight(w.clamp(100, 900))),
            };
        }
        "font-style" => {
            state.font_italic = matches!(v, "italic" | "oblique");
        }
        "text-anchor" => {
            state.text_anchor = match v {
                "middle" => TextAnchor::Middle,
                "end" => TextAnchor::End,
                _ => TextAnchor::Start,
            };
        }
        "dominant-baseline" => {
            state.dominant_baseline = match v {
                "middle" | "central" => Baseline::Middle,
                "hanging" | "text-before-edge" => Baseline::Hanging,
                _ => Baseline::Auto,
            };
        }
        "letter-spacing" => {
            if v.eq_ignore_ascii_case("normal") {
                state.letter_spacing = 0.0;
            } else if let Some(ls) = parse_length(v, state.font_size, state.font_size) {
                state.letter_spacing = ls;
            }
        }
        _ => {}
    }
}

fn parse_fill_rule(raw: &str) -> Option<FillRule> {
    match raw.trim() {
        "evenodd" => Some(FillRule::EvenOdd),
        "nonzero" => Some(FillRule::NonZero),
        _ => None,
    }
}

fn has_paint(paint: &Paint) -> bool {
    !matches!(paint, Paint::None)
}

/// Composites a premultiplied `0xAARRGGBB` `src` layer over premultiplied `dst` scaled by
/// `opacity` (`0..=1`).
fn composite_layer(dst: &mut [u32], src: &[u32], opacity: f32) {
    let op = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    if op == 0 {
        return;
    }
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        if s == 0 {
            continue;
        }
        let sa = div255((s >> 24) * op);
        if sa == 0 {
            continue;
        }
        let sr = div255(((s >> 16) & 0xff) * op);
        let sg = div255(((s >> 8) & 0xff) * op);
        let sb = div255((s & 0xff) * op);
        let inv = 255 - sa;
        let da = sa + div255((*d >> 24) * inv);
        let dr = (sr + div255(((*d >> 16) & 0xff) * inv)).min(255);
        let dg = (sg + div255(((*d >> 8) & 0xff) * inv)).min(255);
        let db = (sb + div255((*d & 0xff) * inv)).min(255);
        *d = (da.min(255) << 24) | (dr << 16) | (dg << 8) | db;
    }
}

/// Converts premultiplied `0xAARRGGBB` pixels to straight 8-bit RGBA bytes.
fn unpremultiply_to_rgba(pixels: &[u32]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &p in pixels {
        let a = (p >> 24) & 0xff;
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[
                ((p >> 16) & 0xff) as u8,
                ((p >> 8) & 0xff) as u8,
                (p & 0xff) as u8,
                255,
            ]);
        } else {
            let unpremul = |c: u32| -> u8 { ((c * 255 + a / 2) / a).min(255) as u8 };
            rgba.extend_from_slice(&[
                unpremul((p >> 16) & 0xff),
                unpremul((p >> 8) & 0xff),
                unpremul(p & 0xff),
                a as u8,
            ]);
        }
    }
    rgba
}
