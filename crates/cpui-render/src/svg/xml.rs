//! Minimal XML and inline `<style>` parser for SVG documents.

use crate::svg::SvgError;

/// Maximum XML element nesting depth allowed while parsing.
const MAX_DEPTH: usize = 64;

/// Maximum number of XML elements allowed in one document.
const MAX_ELEMENTS: usize = 65_536;

/// A parsed XML element node.
#[derive(Debug, Clone)]
pub(crate) struct XmlElement {
    /// Local element name (any namespace prefix stripped, e.g. `svg:path` -> `path`).
    pub(crate) tag: String,
    /// Attributes in source order, with local names (`xlink:href` -> `href`).
    pub(crate) attrs: Vec<(String, String)>,
    /// Child nodes (elements and character text).
    pub(crate) children: Vec<XmlNode>,
}

/// Either a child element or character data inside an XML element.
#[derive(Debug, Clone)]
pub(crate) enum XmlNode {
    Element(XmlElement),
    Text(String),
}

impl XmlElement {
    /// Returns the last attribute value matching `name`.
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// A parsed CSS rule from an SVG `<style>` element.
#[derive(Debug, Clone)]
pub(crate) struct CssRule {
    pub(crate) selector: CssSelector,
    pub(crate) declarations: Vec<(String, String)>,
}

/// Simple CSS selector supported in SVG `<style>` blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CssSelector {
    Tag(String),
    Class(String),
    Id(String),
}

/// Parses an XML document and returns its root element.
pub(crate) fn parse_xml(input: &str) -> Result<XmlElement, SvgError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut reader = XmlReader {
        src: input,
        pos: 0,
        elements: 0,
    };
    reader.skip_prolog()?;
    let root = reader.parse_element(0)?;
    Ok(root)
}

struct XmlReader<'a> {
    src: &'a str,
    pos: usize,
    elements: usize,
}

impl<'a> XmlReader<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn starts_with(&self, needle: &str) -> bool {
        self.rest().starts_with(needle)
    }

    fn advance(&mut self, n: usize) {
        self.pos += n;
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn skip_prolog(&mut self) -> Result<(), SvgError> {
        loop {
            self.skip_ws();
            if self.starts_with("<?") {
                let end = self
                    .rest()
                    .find("?>")
                    .ok_or_else(|| SvgError::new("unclosed XML declaration"))?;
                self.advance(end + 2);
            } else if self.starts_with("<!--") {
                let end =
                    self.rest().find("-->").ok_or_else(|| SvgError::new("unclosed XML comment"))?;
                self.advance(end + 3);
            } else if self.starts_with("<!DOCTYPE") || self.starts_with("<!doctype") {
                self.skip_doctype()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn skip_doctype(&mut self) -> Result<(), SvgError> {
        let mut depth = 0usize;
        let mut quote: Option<u8> = None;
        while let Some(b) = self.peek() {
            self.pos += 1;
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'<' => depth += 1,
                b'>' => {
                    if depth <= 1 {
                        return Ok(());
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        Err(SvgError::new("unclosed DOCTYPE declaration"))
    }

    fn read_name(&mut self) -> Result<&'a str, SvgError> {
        let start = self.pos;
        while let Some(c) = self.rest().chars().next() {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.') || !c.is_ascii() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(SvgError::new("expected XML name"));
        }
        Ok(&self.src[start..self.pos])
    }

    fn parse_element(&mut self, depth: usize) -> Result<XmlElement, SvgError> {
        if depth >= MAX_DEPTH {
            return Err(SvgError::new("SVG nesting is too deep"));
        }
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(SvgError::new("SVG has too many elements"));
        }
        if !self.starts_with("<")
            || self.starts_with("</")
            || self.starts_with("<!")
            || self.starts_with("<?")
        {
            return Err(SvgError::new("expected start tag"));
        }
        self.advance(1);
        let raw_tag = self.read_name()?;
        let tag = local_name(raw_tag).to_string();

        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.starts_with("/>") {
                self.advance(2);
                self_closing = true;
                break;
            }
            if self.starts_with(">") {
                self.advance(1);
                break;
            }
            if self.rest().is_empty() {
                return Err(SvgError::new("unexpected end of SVG inside tag"));
            }
            let attr_raw = self.read_name()?;
            let attr_name = local_name(attr_raw).to_string();
            self.skip_ws();
            if !self.starts_with("=") {
                return Err(SvgError::new("expected '=' after attribute name"));
            }
            self.advance(1);
            self.skip_ws();
            let value = self.read_attr_value()?;
            attrs.push((attr_name, value));
        }

        let mut children = Vec::new();
        if !self_closing {
            loop {
                if self.rest().is_empty() {
                    return Err(SvgError::new("unclosed XML element"));
                }
                if self.starts_with("</") {
                    self.advance(2);
                    self.skip_ws();
                    let close_raw = self.read_name()?;
                    if local_name(close_raw) != tag {
                        return Err(SvgError::new("mismatched closing tag"));
                    }
                    self.skip_ws();
                    if !self.starts_with(">") {
                        return Err(SvgError::new("expected '>' in closing tag"));
                    }
                    self.advance(1);
                    break;
                }
                if self.starts_with("<!--") {
                    let end = self
                        .rest()
                        .find("-->")
                        .ok_or_else(|| SvgError::new("unclosed XML comment"))?;
                    self.advance(end + 3);
                } else if self.starts_with("<![CDATA[") {
                    self.advance(9);
                    let end = self
                        .rest()
                        .find("]]>")
                        .ok_or_else(|| SvgError::new("unclosed CDATA section"))?;
                    let cdata = &self.rest()[..end];
                    if !cdata.is_empty() {
                        children.push(XmlNode::Text(cdata.to_string()));
                    }
                    self.advance(end + 3);
                } else if self.starts_with("<?") {
                    let end = self
                        .rest()
                        .find("?>")
                        .ok_or_else(|| SvgError::new("unclosed processing instruction"))?;
                    self.advance(end + 2);
                } else if self.starts_with("<") {
                    children.push(XmlNode::Element(self.parse_element(depth + 1)?));
                } else {
                    let next_lt = self.rest().find('<').unwrap_or(self.rest().len());
                    let text = decode_entities(&self.rest()[..next_lt]);
                    self.advance(next_lt);
                    if !text.is_empty() {
                        children.push(XmlNode::Text(text));
                    }
                }
            }
        }

        Ok(XmlElement {
            tag,
            attrs,
            children,
        })
    }

    fn read_attr_value(&mut self) -> Result<String, SvgError> {
        let quote = match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.pos += 1;
                q as char
            }
            _ => return Err(SvgError::new("expected quoted attribute value")),
        };
        let end = self
            .rest()
            .find(quote)
            .ok_or_else(|| SvgError::new("unterminated attribute value"))?;
        let raw = &self.rest()[..end];
        self.advance(end + 1);
        Ok(decode_entities(raw))
    }
}

/// Strips a namespace prefix (`prefix:local` -> `local`).
fn local_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// Decodes standard XML predefined entities and numeric character references.
fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';') {
            let entity = &rest[..semi];
            let decoded = match entity {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &rest[semi + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}

/// Parses inline `prop: value; ...` CSS declarations.
pub(crate) fn parse_declarations(input: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in input.split(';') {
        let Some((k, v)) = entry.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        let val = val.strip_suffix("!important").map_or(val, str::trim);
        if !key.is_empty() && !val.is_empty() {
            out.push((key, val.to_string()));
        }
    }
    out
}

/// Parses simple CSS rules from an SVG `<style>` block (`.class`, `#id`, or `tag`).
pub(crate) fn parse_stylesheet(css: &str) -> Vec<CssRule> {
    let cleaned = strip_css_comments(css);
    let mut rules = Vec::new();
    let mut rest = cleaned.as_str();
    while let Some(open) = rest.find('{') {
        let selectors = rest[..open].trim();
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let body = &after[..close];
        rest = &after[close + 1..];
        // Skip at-rules like `@media` or `@font-face`.
        if selectors.starts_with('@') {
            continue;
        }
        let declarations = parse_declarations(body);
        if declarations.is_empty() {
            continue;
        }
        for sel in selectors.split(',') {
            let sel = sel.trim();
            if sel.is_empty() || sel.contains([' ', '>', '+', '~', ':', '[']) {
                continue;
            }
            let parsed = if let Some(class) = sel.strip_prefix('.') {
                (!class.is_empty() && !class.contains('.'))
                    .then(|| CssSelector::Class(class.to_string()))
            } else if let Some(id) = sel.strip_prefix('#') {
                (!id.is_empty()).then(|| CssSelector::Id(id.to_string()))
            } else if !sel.contains('.') && !sel.contains('#') {
                Some(CssSelector::Tag(sel.to_ascii_lowercase()))
            } else {
                None
            };
            if let Some(selector) = parsed {
                rules.push(CssRule {
                    selector,
                    declarations: declarations.clone(),
                });
            }
        }
    }
    rules
}

fn strip_css_comments(css: &str) -> String {
    if !css.contains("/*") {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        if let Some(end) = rest.find("*/") {
            rest = &rest[end + 2..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}
