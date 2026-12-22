//! Test helper querying CoreText advances.

use super::*;

impl SystemOutlines {
    /// Returns CoreText's advance of `glyph`, scaled to 1 em = `em`.
    pub(crate) fn advance(&self, glyph: u16, em: f32) -> f32 {
        let glyphs = [cg::Glyph::new(glyph)];
        let total = self.font.advance_for_glyphs(ct::FontOrientation::Horizontal, &glyphs);
        total as f32 * em / SIZE as f32
    }
}
