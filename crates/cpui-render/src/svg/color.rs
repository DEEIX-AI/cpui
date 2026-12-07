//! CSS and SVG color and paint-server value parsing.

use crate::Color;

/// A parsed SVG `fill` or `stroke` paint value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Paint {
    None,
    CurrentColor,
    Color(Color),
    /// Reference to a `<linearGradient>` or `<radialGradient>` by `id`, with optional fallback.
    Url(String, Option<Box<Paint>>),
}

/// Parses an SVG `fill` or `stroke` paint attribute.
pub(crate) fn parse_paint(raw: &str) -> Option<Paint> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") {
        return Some(Paint::None);
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some(Paint::CurrentColor);
    }
    if let Some((id, rest)) = parse_url_ref(s) {
        let fallback = if rest.is_empty() {
            None
        } else {
            parse_paint(rest).map(Box::new)
        };
        return Some(Paint::Url(id.to_string(), fallback));
    }
    parse_color(s).map(Paint::Color)
}

/// Extracts `id` from `url(#id)` (with optional quotes) and returns `(id, trailing_str)`.
pub(crate) fn parse_url_ref(raw: &str) -> Option<(&str, &str)> {
    let s = raw.trim();
    let rest = s.strip_prefix("url(").or_else(|| s.strip_prefix("URL("))?;
    let close = rest.find(')')?;
    let inner = rest[..close].trim().trim_matches(['"', '\'']).trim();
    let id = inner.strip_prefix('#')?;
    let trailing = rest[close + 1..].trim();
    (!id.is_empty()).then_some((id, trailing))
}

/// Parses a CSS/SVG color string (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`,
/// `rgba(...)`, `hsl(...)`, `hsla(...)`, `transparent`, or standard CSS color keywords).
pub(crate) fn parse_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_rgb_fn(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|v| v.strip_suffix(')'))
    {
        return parse_hsl_fn(inner);
    }
    if lower == "transparent" {
        return Some(Color::hex(0).alpha(0.0));
    }
    named_color(&lower).map(Color::hex)
}

fn parse_hex(hex: &str) -> Option<Color> {
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let bytes = hex.as_bytes();
    let (r, g, b, a) = match bytes.len() {
        3 => (
            nibble(bytes[0])? * 17,
            nibble(bytes[1])? * 17,
            nibble(bytes[2])? * 17,
            255,
        ),
        4 => (
            nibble(bytes[0])? * 17,
            nibble(bytes[1])? * 17,
            nibble(bytes[2])? * 17,
            nibble(bytes[3])? * 17,
        ),
        6 => (
            nibble(bytes[0])? * 16 + nibble(bytes[1])?,
            nibble(bytes[2])? * 16 + nibble(bytes[3])?,
            nibble(bytes[4])? * 16 + nibble(bytes[5])?,
            255,
        ),
        8 => (
            nibble(bytes[0])? * 16 + nibble(bytes[1])?,
            nibble(bytes[2])? * 16 + nibble(bytes[3])?,
            nibble(bytes[4])? * 16 + nibble(bytes[5])?,
            nibble(bytes[6])? * 16 + nibble(bytes[7])?,
        ),
        _ => return None,
    };
    Some(Color {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    })
}

fn parse_rgb_fn(inner: &str) -> Option<Color> {
    let (rgb_part, slash_alpha) = match inner.split_once('/') {
        Some((left, right)) => (left, Some(right.trim())),
        None => (inner, None),
    };
    let tokens: Vec<&str> = rgb_part
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.len() < 3 || tokens.len() > 4 {
        return None;
    }
    let chan = |tok: &str| -> Option<f32> {
        if let Some(pct) = tok.strip_suffix('%') {
            Some((pct.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
        } else {
            Some((tok.parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0))
        }
    };
    let r = chan(tokens[0])?;
    let g = chan(tokens[1])?;
    let b = chan(tokens[2])?;
    let alpha_tok = slash_alpha.or_else(|| tokens.get(3).copied());
    let a = match alpha_tok {
        Some(tok) => parse_alpha(tok)?,
        None => 1.0,
    };
    Some(Color { r, g, b, a })
}

fn parse_hsl_fn(inner: &str) -> Option<Color> {
    let (hsl_part, slash_alpha) = match inner.split_once('/') {
        Some((left, right)) => (left, Some(right.trim())),
        None => (inner, None),
    };
    let tokens: Vec<&str> = hsl_part
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.len() < 3 || tokens.len() > 4 {
        return None;
    }
    let h_str = tokens[0].strip_suffix("deg").unwrap_or(tokens[0]);
    let h = h_str.parse::<f32>().ok()?.rem_euclid(360.0) / 360.0;
    let s = (tokens[1].strip_suffix('%')?.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0);
    let l = (tokens[2].strip_suffix('%')?.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0);
    let alpha_tok = slash_alpha.or_else(|| tokens.get(3).copied());
    let a = match alpha_tok {
        Some(tok) => parse_alpha(tok)?,
        None => 1.0,
    };

    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hue = |mut t: f32| -> f32 {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            }
        };
        (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
    };
    Some(Color { r, g, b, a })
}

fn parse_alpha(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        Some((pct.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    } else {
        Some(tok.parse::<f32>().ok()?.clamp(0.0, 1.0))
    }
}

/// Resolves SVG/CSS named colors to 24-bit RGB hex values.
fn named_color(name: &str) -> Option<u32> {
    Some(match name {
        // Basic CSS/SVG 16 + common UI neutrals and hues.
        "black" => 0x000000,
        "white" => 0xffffff,
        "silver" => 0xc0c0c0,
        "gray" | "grey" => 0x808080,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "dimgray" | "dimgrey" => 0x696969,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "gainsboro" => 0xdcdcdc,
        "whitesmoke" => 0xf5f5f5,
        "snow" => 0xfffafa,
        "ivory" => 0xfffff0,
        "linen" => 0xfaf0e6,
        "beige" => 0xf5f5dc,
        "slategray" | "slategrey" => 0x708090,
        "lightslategray" | "lightslategrey" => 0x778899,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        "red" => 0xff0000,
        "darkred" => 0x8b0000,
        "crimson" => 0xdc143c,
        "firebrick" => 0xb22222,
        "maroon" => 0x800000,
        "indianred" => 0xcd5c5c,
        "lightcoral" => 0xf08080,
        "salmon" => 0xfa8072,
        "darksalmon" => 0xe9967a,
        "lightsalmon" => 0xffa07a,
        "coral" => 0xff7f50,
        "tomato" => 0xff6347,
        "orangered" => 0xff4500,
        "orange" => 0xffa500,
        "darkorange" => 0xff8c00,
        "gold" => 0xffd700,
        "yellow" => 0xffff00,
        "lightyellow" => 0xffffe0,
        "khaki" => 0xf0e68c,
        "darkkhaki" => 0xbdb76b,
        "olive" => 0x808000,
        "yellowgreen" => 0x9acd32,
        "greenyellow" => 0xadff2f,
        "chartreuse" => 0x7fff00,
        "lawngreen" => 0x7cfc00,
        "lime" => 0x00ff00,
        "limegreen" => 0x32cd32,
        "green" => 0x008000,
        "darkgreen" => 0x006400,
        "forestgreen" => 0x228b22,
        "seagreen" => 0x2e8b57,
        "mediumseagreen" => 0x3cb371,
        "springgreen" => 0x00ff7f,
        "lightgreen" => 0x90ee90,
        "palegreen" => 0x98fb98,
        "darkolivegreen" => 0x556b2f,
        "olivedrab" => 0x6b8e23,
        "teal" => 0x008080,
        "darkcyan" => 0x008b8b,
        "lightseagreen" => 0x20b2aa,
        "cadetblue" => 0x5f9ea0,
        "aqua" | "cyan" => 0x00ffff,
        "lightcyan" => 0xe0ffff,
        "aquamarine" => 0x7fffd4,
        "turquoise" => 0x40e0d0,
        "mediumturquoise" => 0x48d1cc,
        "darkturquoise" => 0x00ced1,
        "steelblue" => 0x4682b4,
        "lightsteelblue" => 0xb0c4de,
        "powderblue" => 0xb0e0e6,
        "lightblue" => 0xadd8e6,
        "skyblue" => 0x87ceeb,
        "lightskyblue" => 0x87cefa,
        "deepskyblue" => 0x00bfff,
        "dodgerblue" => 0x1e90ff,
        "cornflowerblue" => 0x6495ed,
        "royalblue" => 0x4169e1,
        "blue" => 0x0000ff,
        "mediumblue" => 0x0000cd,
        "darkblue" => 0x00008b,
        "navy" => 0x000080,
        "midnightblue" => 0x191970,
        "indigo" => 0x4b0082,
        "rebeccapurple" => 0x663399,
        "purple" => 0x800080,
        "darkmagenta" => 0x8b008b,
        "darkviolet" => 0x9400d3,
        "darkorchid" => 0x9932cc,
        "blueviolet" => 0x8a2be2,
        "mediumpurple" => 0x9370db,
        "slateblue" => 0x6a5acd,
        "darkslateblue" => 0x483d8b,
        "mediumslateblue" => 0x7b68ee,
        "orchid" => 0xda70d6,
        "violet" => 0xee82ee,
        "plum" => 0xdda0dd,
        "thistle" => 0xd8bfd8,
        "lavender" => 0xe6e6fa,
        "fuchsia" | "magenta" => 0xff00ff,
        "deeppink" => 0xff1493,
        "hotpink" => 0xff69b4,
        "mediumvioletred" => 0xc71585,
        "palevioletred" => 0xdb7093,
        "pink" => 0xffc0cb,
        "lightpink" => 0xffb6c1,
        "brown" => 0xa52a2a,
        "sienna" => 0xa0522d,
        "saddlebrown" => 0x8b4513,
        "chocolate" => 0xd2691e,
        "peru" => 0xcd853f,
        "sandybrown" => 0xf4a460,
        "tan" => 0xd2b48c,
        "wheat" => 0xf5deb3,
        "bisque" => 0xffe4c4,
        "moccasin" => 0xffe4b5,
        "peachpuff" => 0xffdab9,
        "navajowhite" => 0xffdead,
        "cornsilk" => 0xfff8dc,
        "azure" => 0xf0ffff,
        "aliceblue" => 0xf0f8ff,
        "ghostwhite" => 0xf8f8ff,
        "mintcream" => 0xf5fffa,
        "honeydew" => 0xf0fff0,
        "seashell" => 0xfff5ee,
        "oldlace" => 0xfdf5e6,
        "floralwhite" => 0xfffaf0,
        "antiquewhite" => 0xfaebd7,
        "mistyrose" => 0xffe4e1,
        "lavenderblush" => 0xfff0f5,
        _ => return None,
    })
}
