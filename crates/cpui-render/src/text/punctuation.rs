//! Font selection for punctuation with ambiguous East Asian width.

use std::ops::Range;

use swash::text::{Block, Codepoint, Properties, Script};

use crate::FontKind;
use crate::text::font::Fonts;

/// Non-ASCII punctuation with East Asian Width A and Script Common in Unicode 17.
pub(super) fn contextual(c: char) -> bool {
    let code = c as u32;
    (0xA1..=0x203E).contains(&code)
        && matches!(
            code,
            0xA1 | 0xA7 | 0xB6..=0xB7 | 0xBF
                | 0x2010 | 0x2013..=0x2016 | 0x2018..=0x2019
                | 0x201C..=0x201D | 0x2020..=0x2022 | 0x2024..=0x2027
                | 0x2030 | 0x2032..=0x2033 | 0x2035 | 0x203B | 0x203E
        )
}

/// Han, kana, Hangul, Bopomofo, CJK symbols and full-width forms.
pub(super) fn is_cjk(c: char, props: Properties) -> bool {
    matches!(
        props.script(),
        Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo
    ) || matches!(
        props.block(),
        Block::CJKSymbolsandPunctuation
            | Block::CJKCompatibility
            | Block::CJKCompatibilityForms
            | Block::CJKRadicalsSupplement
            | Block::CJKStrokes
            | Block::EnclosedCJKLettersandMonths
            | Block::EnclosedIdeographicSupplement
            | Block::Hiragana
            | Block::IdeographicDescriptionCharacters
            | Block::Katakana
            | Block::Kanbun
            | Block::KangxiRadicals
            | Block::SmallFormVariants
            | Block::VerticalForms
    ) || matches!(c as u32, 0xFF01..=0xFF9F | 0xFFE0..=0xFFE6)
}

/// Remembers the neighbouring fonts of one group of contextual punctuation.
pub(crate) struct PunctuationContext<'a> {
    text: &'a str,
    range: Range<usize>,
    slots: [Option<u8>; 2],
}

impl<'a> PunctuationContext<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            range: 0..0,
            slots: [None; 2],
        }
    }

    /// Tries the nearest ordinary character on either side, starting on the left.
    pub(super) fn glyph(
        &mut self,
        fonts: &mut Fonts,
        (kind, italic): (FontKind, bool),
        at: usize,
        c: char,
    ) -> Option<(u8, u16)> {
        if !self.range.contains(&at) {
            let before = self.text[..at].trim_end_matches(contextual);
            let after = self.text[at + c.len_utf8()..].trim_start_matches(contextual);
            self.range = before.len()..self.text.len() - after.len();
            self.slots = [before.chars().next_back(), after.chars().next()].map(|near| {
                let near = near.filter(|&c| !c.is_ascii() && is_cjk(c, c.properties()))?;
                let (slot, glyph) = fonts.resolve(kind, italic, near);
                (glyph != 0).then_some(slot)
            });
        }
        self.slots.into_iter().flatten().find_map(|slot| {
            let glyph = fonts.face(slot)?.font().charmap().map(c);
            (glyph != 0).then_some((slot, glyph))
        })
    }
}
