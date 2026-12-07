//! SVG path data (`d`) parser and basic shape path builders.

use std::f32::consts::{FRAC_PI_2, TAU};

use zeno::{Command, Point};

use crate::svg::transform::{parse_number_list, scan_number};

/// Kappa constant `(4/3) * tan(pi/8)` for quarter-circle cubic Bézier approximation.
const KAPPA: f32 = 0.552_284_8;

/// Parses an SVG `d` attribute into `zeno::Command`s.
pub(crate) fn parse_path_data(d: &str) -> Vec<Command> {
    let mut cmds = Vec::new();
    let bytes = d.as_bytes();
    let mut pos = 0usize;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut last_cubic_ctrl: Option<(f32, f32)> = None;
    let mut last_quad_ctrl: Option<(f32, f32)> = None;
    let mut active_cmd: u8 = 0;

    let skip_sep = |pos: &mut usize| {
        while *pos < bytes.len() && matches!(bytes[*pos], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            *pos += 1;
        }
    };

    let next_num = |pos: &mut usize| -> Option<f32> {
        skip_sep(pos);
        let (v, next) = scan_number(d, *pos)?;
        *pos = next;
        Some(v)
    };

    let next_flag = |pos: &mut usize| -> Option<bool> {
        skip_sep(pos);
        let b = *bytes.get(*pos)?;
        match b {
            b'0' => {
                *pos += 1;
                Some(false)
            }
            b'1' => {
                *pos += 1;
                Some(true)
            }
            _ => None,
        }
    };

    while pos < bytes.len() {
        skip_sep(&mut pos);
        if pos >= bytes.len() {
            break;
        }
        let b = bytes[pos];
        if b.is_ascii_alphabetic() {
            active_cmd = b;
            pos += 1;
        } else if active_cmd == 0 {
            break;
        }

        let cmd = active_cmd;
        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (next_num(&mut pos), next_num(&mut pos)) else {
                    break;
                };
                cur = if cmd == b'm' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                start = cur;
                cmds.push(Command::MoveTo(Point::new(cur.0, cur.1)));
                // Subsequent implicit coordinate pairs behave as LineTo.
                active_cmd = if cmd == b'm' { b'l' } else { b'L' };
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut pos), next_num(&mut pos)) else {
                    break;
                };
                cur = if cmd == b'l' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cmds.push(Command::LineTo(Point::new(cur.0, cur.1)));
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut pos) else {
                    break;
                };
                cur.0 = if cmd == b'h' { cur.0 + x } else { x };
                cmds.push(Command::LineTo(Point::new(cur.0, cur.1)));
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut pos) else {
                    break;
                };
                cur.1 = if cmd == b'v' { cur.1 + y } else { y };
                cmds.push(Command::LineTo(Point::new(cur.0, cur.1)));
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                ) else {
                    break;
                };
                let (c1, c2, end) = if cmd == b'c' {
                    (
                        (cur.0 + x1, cur.1 + y1),
                        (cur.0 + x2, cur.1 + y2),
                        (cur.0 + x, cur.1 + y),
                    )
                } else {
                    ((x1, y1), (x2, y2), (x, y))
                };
                cmds.push(Command::CurveTo(
                    Point::new(c1.0, c1.1),
                    Point::new(c2.0, c2.1),
                    Point::new(end.0, end.1),
                ));
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
                cur = end;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                ) else {
                    break;
                };
                let c1 = match last_cubic_ctrl {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                let (c2, end) = if cmd == b's' {
                    ((cur.0 + x2, cur.1 + y2), (cur.0 + x, cur.1 + y))
                } else {
                    ((x2, y2), (x, y))
                };
                cmds.push(Command::CurveTo(
                    Point::new(c1.0, c1.1),
                    Point::new(c2.0, c2.1),
                    Point::new(end.0, end.1),
                ));
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
                cur = end;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                ) else {
                    break;
                };
                let (c, end) = if cmd == b'q' {
                    ((cur.0 + x1, cur.1 + y1), (cur.0 + x, cur.1 + y))
                } else {
                    ((x1, y1), (x, y))
                };
                cmds.push(Command::QuadTo(
                    Point::new(c.0, c.1),
                    Point::new(end.0, end.1),
                ));
                last_quad_ctrl = Some(c);
                last_cubic_ctrl = None;
                cur = end;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (next_num(&mut pos), next_num(&mut pos)) else {
                    break;
                };
                let c = match last_quad_ctrl {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                let end = if cmd == b't' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cmds.push(Command::QuadTo(
                    Point::new(c.0, c.1),
                    Point::new(end.0, end.1),
                ));
                last_quad_ctrl = Some(c);
                last_cubic_ctrl = None;
                cur = end;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(x_rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                    next_flag(&mut pos),
                    next_flag(&mut pos),
                    next_num(&mut pos),
                    next_num(&mut pos),
                ) else {
                    break;
                };
                let end = if cmd == b'a' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                push_elliptical_arc(&mut cmds, cur, (rx, ry), x_rot, large, sweep, end);
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cur = end;
            }
            b'Z' | b'z' => {
                cmds.push(Command::Close);
                cur = start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                active_cmd = 0;
            }
            _ => break,
        }
    }
    cmds
}

/// Converts an SVG elliptical arc segment from `from` to `to` into cubic Bézier curves
/// following the SVG 1.1 F.6.5/F.6.6 endpoint-to-center parameterization.
fn push_elliptical_arc(
    cmds: &mut Vec<Command>,
    from: (f32, f32),
    radii: (f32, f32),
    x_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: (f32, f32),
) {
    if (from.0 - to.0).abs() <= 1e-6 && (from.1 - to.1).abs() <= 1e-6 {
        return;
    }
    let mut rx = radii.0.abs();
    let mut ry = radii.1.abs();
    if rx <= 1e-6 || ry <= 1e-6 {
        cmds.push(Command::LineTo(Point::new(to.0, to.1)));
        return;
    }

    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    let dx2 = (from.0 - to.0) * 0.5;
    let dy2 = (from.1 - to.1) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // Ensure radii are large enough to reach both endpoints.
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let lambda = x1p2 / rx2 + y1p2 / ry2;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = rx2 * y1p2 + ry2 * x1p2;
    if den <= 1e-12 {
        cmds.push(Command::LineTo(Point::new(to.0, to.1)));
        return;
    }
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * -(ry * x1p / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (from.0 + to.0) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (from.1 + to.1) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt();
        if len <= 1e-12 {
            return 0.0;
        }
        let ang = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 { -ang } else { ang }
    };

    let vx1 = (x1p - cxp) / rx;
    let vy1 = (y1p - cyp) / ry;
    let vx2 = (-x1p - cxp) / rx;
    let vy2 = (-y1p - cyp) / ry;

    let theta1 = angle(1.0, 0.0, vx1, vy1);
    let mut dtheta = angle(vx1, vy1, vx2, vy2);
    if !sweep && dtheta > 0.0 {
        dtheta -= TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += TAU;
    }

    let segs = (dtheta.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (step * 0.25).tan();

    let map = |ux: f32, uy: f32| -> Point {
        let x = rx * ux;
        let y = ry * uy;
        Point::new(
            cos_phi * x - sin_phi * y + cx,
            sin_phi * x + cos_phi * y + cy,
        )
    };

    let mut t0 = theta1;
    for i in 0..segs {
        let t1 = t0 + step;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let cp1 = map(c0 - alpha * s0, s0 + alpha * c0);
        let cp2 = map(c1 + alpha * s1, s1 - alpha * c1);
        let end = if i + 1 == segs {
            Point::new(to.0, to.1)
        } else {
            map(c1, s1)
        };
        cmds.push(Command::CurveTo(cp1, cp2, end));
        t0 = t1;
    }
}

/// Builds a `<rect>` path, supporting elliptical corner radii `rx` and `ry`.
pub(crate) fn rect_commands(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Vec<Command> {
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let rx = rx.clamp(0.0, w * 0.5);
    let ry = ry.clamp(0.0, h * 0.5);
    if rx <= 0.0 || ry <= 0.0 {
        return vec![
            Command::MoveTo(Point::new(x, y)),
            Command::LineTo(Point::new(x + w, y)),
            Command::LineTo(Point::new(x + w, y + h)),
            Command::LineTo(Point::new(x, y + h)),
            Command::Close,
        ];
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    let x1 = x + w;
    let y1 = y + h;
    vec![
        Command::MoveTo(Point::new(x + rx, y)),
        Command::LineTo(Point::new(x1 - rx, y)),
        Command::CurveTo(
            Point::new(x1 - rx + kx, y),
            Point::new(x1, y + ry - ky),
            Point::new(x1, y + ry),
        ),
        Command::LineTo(Point::new(x1, y1 - ry)),
        Command::CurveTo(
            Point::new(x1, y1 - ry + ky),
            Point::new(x1 - rx + kx, y1),
            Point::new(x1 - rx, y1),
        ),
        Command::LineTo(Point::new(x + rx, y1)),
        Command::CurveTo(
            Point::new(x + rx - kx, y1),
            Point::new(x, y1 - ry + ky),
            Point::new(x, y1 - ry),
        ),
        Command::LineTo(Point::new(x, y + ry)),
        Command::CurveTo(
            Point::new(x, y + ry - ky),
            Point::new(x + rx - kx, y),
            Point::new(x + rx, y),
        ),
        Command::Close,
    ]
}

/// Builds an `<ellipse>` (or `<circle>` when `rx == ry`) path.
pub(crate) fn ellipse_commands(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Command> {
    if rx <= 0.0 || ry <= 0.0 {
        return Vec::new();
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        Command::MoveTo(Point::new(cx + rx, cy)),
        Command::CurveTo(
            Point::new(cx + rx, cy + ky),
            Point::new(cx + kx, cy + ry),
            Point::new(cx, cy + ry),
        ),
        Command::CurveTo(
            Point::new(cx - kx, cy + ry),
            Point::new(cx - rx, cy + ky),
            Point::new(cx - rx, cy),
        ),
        Command::CurveTo(
            Point::new(cx - rx, cy - ky),
            Point::new(cx - kx, cy - ry),
            Point::new(cx, cy - ry),
        ),
        Command::CurveTo(
            Point::new(cx + kx, cy - ry),
            Point::new(cx + rx, cy - ky),
            Point::new(cx + rx, cy),
        ),
        Command::Close,
    ]
}

/// Builds a `<line>` path.
pub(crate) fn line_commands(x1: f32, y1: f32, x2: f32, y2: f32) -> Vec<Command> {
    vec![
        Command::MoveTo(Point::new(x1, y1)),
        Command::LineTo(Point::new(x2, y2)),
    ]
}

/// Builds a `<polyline>` or `<polygon>` path from a `points` attribute.
pub(crate) fn poly_commands(points: &str, close: bool) -> Vec<Command> {
    let nums = parse_number_list(points);
    let pairs = nums.len() / 2;
    if pairs == 0 {
        return Vec::new();
    }
    let mut cmds = Vec::with_capacity(pairs + usize::from(close));
    cmds.push(Command::MoveTo(Point::new(nums[0], nums[1])));
    for &[x, y] in nums[2..pairs * 2].as_chunks::<2>().0 {
        cmds.push(Command::LineTo(Point::new(x, y)));
    }
    if close {
        cmds.push(Command::Close);
    }
    cmds
}

/// Computes the tight user-space bounding box `(min_x, min_y, max_x, max_y)` of `cmds` (using
/// control points as a conservative bound, fast and exact for objectBoundingBox gradients/clips).
pub(crate) fn commands_bbox(cmds: &[Command]) -> Option<crate::Rect> {
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut push = |p: Point| {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    };
    for &cmd in cmds {
        match cmd {
            Command::MoveTo(p) | Command::LineTo(p) => push(p),
            Command::QuadTo(c, p) => {
                push(c);
                push(p);
            }
            Command::CurveTo(c1, c2, p) => {
                push(c1);
                push(c2);
                push(p);
            }
            Command::Close => {}
        }
    }
    if !min_x.is_finite() {
        return None;
    }
    Some(crate::Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    ))
}
