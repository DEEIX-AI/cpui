//! What a layout node draws, and recorded canvas commands.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use cpui_render::{
    Color, FillRule, Font, Frame, LineCap, LineJoin, PathBuilder, PathSpan, PathStorage, Rect,
    StrokeStyle,
};

use crate::id::FxHasher;
use crate::style::Align;
use crate::ui::Bitmap;
use crate::ui::IconName;
use crate::wrap::LineBox;

#[derive(Debug, Clone)]
pub(crate) enum Content {
    Box,
    Text {
        text: Range<u32>,
        font: Font,
        color: Color,
        /// Wraps to the container's width.
        wrap: bool,
        /// Wraps to at most this many lines.
        line_clamp: Option<u32>,
        /// Wrapped lines in `Context::lines`. Without wrapping: empty, or the one truncated line.
        lines: Range<u32>,
        /// Its last line ends with an ellipsis.
        ellipsis: bool,
        metrics: LineBox,
        align: Align,
        /// Selected bytes of `text`; empty without a selection.
        selection: Range<u32>,
    },
    /// A paragraph of styled runs (see [`crate::rich`]).
    Rich {
        text: Range<u32>,
        /// The paragraph's font, for its line metrics and the ellipsis.
        font: Font,
        /// The paragraph's color, for the ellipsis.
        color: Color,
        wrap: bool,
        /// Wraps to at most this many lines.
        line_clamp: Option<u32>,
        /// Its runs in `Context::runs` and links in `Context::links`.
        runs: Range<u32>,
        links: Range<u32>,
        /// Its lines in `Context::lines` and their pieces in `Context::pieces`.
        lines: Range<u32>,
        pieces: Range<u32>,
        metrics: LineBox,
        /// Where the ellipsis ending the last line starts, from the content left.
        ellipsis: Option<f32>,
        align: Align,
        /// Selected bytes of `text`; empty without a selection.
        selection: Range<u32>,
    },
    Input {
        text: Range<u32>,
        preedit: Range<u32>,
        /// IME caret bytes in the preedit text; non-empty marks the segment being converted.
        preedit_cursor: (u32, u32),
        caret: u32,
        /// Selected bytes of `text`; empty without a selection.
        selection: Range<u32>,
        /// Lines in `Context::input_lines`; one for a single-line input.
        lines: Range<u32>,
        /// Caret top left in the text area, in logical pixels, after scrolling.
        caret_at: (f32, f32),
        /// Left and up scroll, in logical pixels.
        scroll: (f32, f32),
        /// Baseline distance between lines, in logical pixels.
        advance: f32,
        placeholder: bool,
        focused: bool,
        size: f32,
    },
    /// `checked` is the fill progress, `mixed` the check-to-dash progress and `hover` the
    /// pointer's (0–1).
    Check {
        checked: f32,
        mixed: f32,
        hover: f32,
    },
    /// `on` is the selection progress and `hover` the pointer's (0–1).
    Radio {
        on: f32,
        hover: f32,
    },
    /// `on` is the progress, `hover` and `press` the pointer's (each 0–1).
    Switch {
        on: f32,
        hover: f32,
        press: f32,
    },
    /// Recorded by [`Ui::canvas`](crate::Ui::canvas) at `size`, taken from the previous frame.
    Drawing {
        cmds: Range<u32>,
        size: (f32, f32),
    },
    Image(Bitmap),
    Custom {
        key: u32,
        revision: Option<u64>,
    },
}

impl Content {
    /// How far glyphs taller than their lines reach past the node.
    pub(crate) fn overflow(&self) -> f32 {
        match self {
            Content::Text { metrics, .. } | Content::Rich { metrics, .. } => metrics.overflow(),
            Content::Switch { .. } => 2.0,
            _ => 0.0,
        }
    }
}

/// A canvas command, in logical pixels from the canvas's top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Cmd {
    Rect {
        rect: Rect,
        color: Color,
        radius: f32,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Color,
    },
    Circle {
        center: (f32, f32),
        radius: f32,
        width: f32,
        color: Color,
    },
    Text {
        at: (f32, f32),
        text: (u32, u32),
        font: Font,
        color: Color,
    },
    Icon {
        name: IconName,
        rect: Rect,
        color: Color,
    },
    /// Path fill or stroke recorded in `Context::paths`. Split the 64-bit content hash into two
    /// `u32`s so `Cmd` keeps 4-byte alignment and stays 44 bytes.
    Path { index: u32, hash: [u32; 2] },
}

const _: () = assert!(std::mem::size_of::<Cmd>() == 44);

/// Function pointer installed when a path command is recorded, so unused path code is eliminated
/// by LTO.
pub(crate) type ReplayPath = fn(&mut Frame<'_>, &PathArena, u32, (f32, f32), Rect);

/// Fill or stroke parameters stored in [`PathArena`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum PathOpKind {
    Fill(FillRule),
    Stroke {
        width: f32,
        cap: LineCap,
        join: LineJoin,
        miter_limit: f32,
        dashes: (u32, u32),
        dash_offset: f32,
    },
}

/// One recorded path operation in [`PathArena`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PathOp {
    pub(crate) span: PathSpan,
    pub(crate) color: Color,
    pub(crate) kind: PathOpKind,
}

/// Frame-reused arena of canvas path geometry, dash patterns and stroke styles.
#[derive(Default)]
pub(crate) struct PathArena {
    pub(crate) storage: PathStorage,
    pub(crate) dashes: Vec<f32>,
    pub(crate) ops: Vec<PathOp>,
}

impl PathArena {
    pub(crate) fn clear(&mut self) {
        self.storage.clear();
        self.dashes.clear();
        self.ops.clear();
    }

    pub(crate) fn push_fill(
        &mut self,
        rule: FillRule,
        color: Color,
        build: impl FnOnce(&mut PathBuilder<'_>),
    ) -> (u32, [u32; 2]) {
        let (span, path_hash) = self.storage.record(build);
        let mut h = FxHasher::default();
        0u8.hash(&mut h);
        path_hash.hash(&mut h);
        rule.hash(&mut h);
        hash_color_bits(color, &mut h);
        let index = self.ops.len() as u32;
        self.ops.push(PathOp {
            span,
            color,
            kind: PathOpKind::Fill(rule),
        });
        (index, split_u64(h.finish()))
    }

    pub(crate) fn push_stroke(
        &mut self,
        style: StrokeStyle<'_>,
        color: Color,
        build: impl FnOnce(&mut PathBuilder<'_>),
    ) -> (u32, [u32; 2]) {
        let (span, path_hash) = self.storage.record(build);
        let (width, cap, join, miter_limit, dashes, dash_offset) = style.parts();
        let d0 = self.dashes.len() as u32;
        self.dashes.extend_from_slice(dashes);
        let d1 = self.dashes.len() as u32;

        let mut h = FxHasher::default();
        1u8.hash(&mut h);
        path_hash.hash(&mut h);
        width.to_bits().hash(&mut h);
        cap.hash(&mut h);
        join.hash(&mut h);
        miter_limit.to_bits().hash(&mut h);
        dash_offset.to_bits().hash(&mut h);
        for &d in dashes {
            d.to_bits().hash(&mut h);
        }
        hash_color_bits(color, &mut h);

        let index = self.ops.len() as u32;
        self.ops.push(PathOp {
            span,
            color,
            kind: PathOpKind::Stroke {
                width,
                cap,
                join,
                miter_limit,
                dashes: (d0, d1),
                dash_offset,
            },
        });
        (index, split_u64(h.finish()))
    }
}

fn hash_color_bits(c: Color, h: &mut FxHasher) {
    [c.r, c.g, c.b, c.a].map(f32::to_bits).hash(h);
}

fn split_u64(v: u64) -> [u32; 2] {
    [v as u32, (v >> 32) as u32]
}
