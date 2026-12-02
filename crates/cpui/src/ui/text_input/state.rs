//! Per-input state kept in the context: undo and redo history, and the scrollbar's grab.
//!
//! Upstream 0.1.1 has neither undo nor a scrollbar in text inputs. The state is
//! keyed by the input's id and dropped by the context once the input is no longer shown.

use std::any::Any;
use std::time::Duration;

use crate::context::Context;
use crate::edit::Cursor;
use crate::id::Id;
use crate::platform::Instant;

/// Undo steps kept; the oldest are dropped first.
const LIMIT: usize = 100;
/// Edits of one kind closer together than this undo together, as one run of typing or deleting.
const GROUP: Duration = Duration::from_secs(1);

/// How an edit groups with the ones around it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EditKind {
    /// Typed or pasted-in text, and newlines.
    Typing,
    /// Backspace and Delete.
    Deleting,
    /// Anything else: cuts, done programmatic edits, text set by assistive technology.
    Other,
}

#[derive(Default)]
struct History {
    undo: Vec<(String, Cursor)>,
    redo: Vec<(String, Cursor)>,
    group: Option<Group>,
}

/// The last edit, which the next one of the same kind may join.
#[derive(Clone, Copy)]
struct Group {
    kind: EditKind,
    at: Instant,
    /// Where the selection was after the edit.
    end: Cursor,
}

/// Whether an edit of `kind`, starting at `before`, would open a new undo step rather than join
/// the previous one. Callers snapshot the text only when it does, so runs of typing do not clone
/// on every frame.
pub(super) fn opens_step(ctx: &mut Context, key: Id, kind: EditKind, before: Cursor) -> bool {
    let now = ctx.now();
    !history(ctx, key).group.is_some_and(|group| {
        group.kind == kind && group.end == before && now.saturating_duration_since(group.at) < GROUP
    })
}

/// Keeps `before`, the text and selection as they were before an edit, so that undo can return
/// to them; `after` is where the edit left the selection.
///
/// Consecutive edits of one kind, within a second and with nothing moving the selection between
/// them, form one undo step. `before` is only stored when the edit opens a step, so a merged
/// edit may pass the same text back without the caller having cloned it.
pub(super) fn record(
    ctx: &mut Context,
    key: Id,
    kind: EditKind,
    before: (String, Cursor),
    after: Cursor,
) {
    let now = ctx.now();
    let history = history(ctx, key);
    let continues = history.group.is_some_and(|group| {
        group.kind == kind
            && group.end == before.1
            && now.saturating_duration_since(group.at) < GROUP
    });
    history.group = Some(Group {
        kind,
        at: now,
        end: after,
    });
    if !continues {
        history.undo.push(before);
        if history.undo.len() > LIMIT {
            history.undo.remove(0);
        }
    }
    history.redo.clear();
}

/// Restores the text and selection from before the last undo step; false with no history.
pub(super) fn undo(ctx: &mut Context, key: Id, value: &mut String, cursor: &mut Cursor) -> bool {
    let history = history(ctx, key);
    let Some((text, at)) = history.undo.pop() else {
        return false;
    };
    history.redo.push((std::mem::replace(value, text), *cursor));
    *cursor = at.clamp(value);
    history.group = None;
    true
}

/// Applies the last undone step again; false with no history.
pub(super) fn redo(ctx: &mut Context, key: Id, value: &mut String, cursor: &mut Cursor) -> bool {
    let history = history(ctx, key);
    let Some((text, at)) = history.redo.pop() else {
        return false;
    };
    history.undo.push((std::mem::replace(value, text), *cursor));
    *cursor = at.clamp(value);
    history.group = None;
    true
}

/// `Ui::local_mut` for code that already holds the context.
pub(super) fn local_mut<T: 'static, R>(
    ctx: &mut Context,
    key: Id,
    init: impl FnOnce() -> T,
    f: impl FnOnce(&mut T) -> R,
) -> R {
    let frame = ctx.frames;
    let slot = ctx.locals.entry(key).or_insert_with(|| (Box::new(()) as Box<dyn Any>, frame));
    slot.1 = frame;
    if let Some(value) = slot.0.downcast_mut::<T>() {
        return f(value);
    }
    // First use, or the key changed type.
    let mut value = Box::new(init());
    let result = f(&mut value);
    slot.0 = value;
    result
}

/// Marks the history as used this pass, so the context does not drop it between builds.
pub(super) fn keep(ctx: &mut Context, key: Id) {
    local_mut(ctx, key, History::default, |_| ());
}

/// The history kept for the input `key`, created on first use.
fn history(ctx: &mut Context, key: Id) -> &mut History {
    let frame = ctx.frames;
    let slot = ctx
        .locals
        .entry(key)
        .or_insert_with(|| (Box::new(History::default()) as Box<dyn Any>, frame));
    slot.1 = frame;
    if !slot.0.is::<History>() {
        slot.0 = Box::new(History::default());
    }
    slot.0.downcast_mut::<History>().expect("just set")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    fn key() -> Id {
        Id::ROOT.with("history-test")
    }

    #[test]
    fn undo_restores_the_text_and_selection_and_redo_replays() {
        let mut ctx = Context::new(Theme::light());
        let (key, mut text) = (key(), String::new());
        text.push_str("hello");
        let mut cursor = Cursor::at(5);
        record(
            &mut ctx,
            key,
            EditKind::Other,
            (String::new(), Cursor::at(0)),
            cursor,
        );
        assert!(undo(&mut ctx, key, &mut text, &mut cursor));
        assert_eq!((text.as_str(), cursor), ("", Cursor::at(0)));
        assert!(redo(&mut ctx, key, &mut text, &mut cursor));
        assert_eq!((text.as_str(), cursor), ("hello", Cursor::at(5)));
        assert!(!redo(&mut ctx, key, &mut text, &mut cursor));
    }

    #[test]
    fn a_run_of_typing_undoes_together() {
        let mut ctx = Context::new(Theme::light());
        let (key, mut text, mut cursor) = (key(), String::new(), Cursor::at(0));
        for ((before, before_at), at, typed) in
            [(("", 0), 1, "a"), (("a", 1), 2, "b"), (("ab", 2), 3, "c")]
        {
            record(
                &mut ctx,
                key,
                EditKind::Typing,
                (before.to_owned(), Cursor::at(before_at)),
                Cursor::at(at),
            );
            text.push_str(typed);
            cursor = Cursor::at(at);
        }
        assert_eq!(text, "abc");
        assert!(undo(&mut ctx, key, &mut text, &mut cursor));
        assert_eq!((text.as_str(), cursor), ("", Cursor::at(0)));
    }

    #[test]
    fn a_moved_caret_starts_a_new_step_and_an_edit_clears_redo() {
        let mut ctx = Context::new(Theme::light());
        let (key, mut text, mut cursor) = (key(), "ab".to_owned(), Cursor::at(2));
        record(
            &mut ctx,
            key,
            EditKind::Typing,
            ("a".to_owned(), Cursor::at(1)),
            Cursor::at(2),
        );
        // The caret moved between the two edits, so this one is its own step.
        record(
            &mut ctx,
            key,
            EditKind::Typing,
            ("ab".to_owned(), Cursor::at(0)),
            Cursor::at(1),
        );
        assert!(undo(&mut ctx, key, &mut text, &mut cursor));
        assert_eq!((text.as_str(), cursor), ("ab", Cursor::at(0)));
        assert!(undo(&mut ctx, key, &mut text, &mut cursor));
        assert_eq!((text.as_str(), cursor), ("a", Cursor::at(1)));
        // A new edit drops the redo steps.
        record(
            &mut ctx,
            key,
            EditKind::Deleting,
            ("a".to_owned(), Cursor::at(1)),
            Cursor::at(0),
        );
        assert!(!redo(&mut ctx, key, &mut text, &mut cursor));
    }
}
