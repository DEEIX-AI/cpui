//! Serializes the interface state that makes sense to keep across a hot reload.

use std::collections::VecDeque;
use std::time::Duration;

use cpui_render::Rect;

use super::{Context, DialogState, ScrollState};
use crate::edit::{Affinity, Cursor, History, Join, STEPS, Step};
use crate::id::{Id, IdMap};
use crate::platform::Instant;
use crate::ui::list::{ListRows, ListRowsSnapshot};

const MAGIC: &[u8; 8] = b"CPUICST1";
const VERSION: u32 = 3;
const MAX_ITEMS: u32 = 1_000_000;
const MAX_TEXT: u32 = 16 * 1024 * 1024;

/// Writes an interface snapshot. Only stable interaction state is included: focus, scroll
/// offsets and measured list rows, open toggles/popups/menus/dialogs, text selection/caret and
/// undo histories. Transient
/// state (hover, presses, drags, animations, timers, caches and `Ui::local` values) is not.
///
/// The snapshot is versioned; restore returns `false` without changing the context when the bytes
/// are malformed, truncated or from another version. Entries whose widget is no longer declared
/// are discarded by the first frame that lays out.
///
/// # Examples
///
/// ```
/// use cpui::{Context, Offscreen, Theme};
///
/// # fn main() -> Result<(), cpui::Error> {
/// # struct Counter;
/// # impl cpui::App for Counter {
/// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) { ui.text("Counter"); }
/// # }
/// # let mut target = Offscreen::new(200.0, 100.0, 1.0)?;
/// # let mut app = Counter;
/// let mut ctx = Context::new(Theme::light());
/// ctx.frame(&mut target, &mut app);
/// let saved = ctx.snapshot();
/// let mut next = Context::new(Theme::light());
/// assert!(next.restore(&saved));
/// # Ok(())
/// # }
/// ```
impl Context {
    /// Returns a snapshot of persistent interface state; see [`Context::restore`].
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Context, Theme};
    /// let ctx = Context::new(Theme::light());
    /// assert!(!ctx.snapshot().is_empty());
    /// ```
    pub fn snapshot(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes.extend_from_slice(MAGIC);
        w.u32(VERSION);

        w.opt_id(self.focus);
        w.bool(self.focus_visible);

        let scroll: Vec<_> = self
            .scroll
            .iter()
            .filter(|(_, state)| state.offset.is_finite())
            .take(MAX_ITEMS as usize)
            .map(|(&id, state)| (id, state.offset))
            .collect();
        w.u32(scroll.len() as u32);
        for (id, offset) in scroll {
            w.id(id);
            w.f32(offset);
        }

        let lists: Vec<_> = self
            .lists
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, list)| (id, list.snapshot()))
            .collect();
        w.u32(lists.len() as u32);
        for (id, list) in lists {
            w.id(id);
            w.u64(list.top as u64);
            w.u64(list.count as u64);
            w.f32(list.fixed);
            w.opt_id(list.key);
            match list.heights {
                Some((estimate, rows)) => {
                    w.u8(1);
                    w.f32(estimate);
                    let count = rows.len().min(MAX_ITEMS as usize);
                    w.u32(count as u32);
                    for height in rows.iter().take(count) {
                        w.f32(*height);
                    }
                }
                None => w.u8(0),
            }
        }

        let toggles: Vec<_> = self
            .toggles
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, &(on, _))| (id, on))
            .collect();
        w.u32(toggles.len() as u32);
        for (id, on) in toggles {
            w.id(id);
            w.bool(on);
        }

        let inside: Vec<_> = self
            .inside
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, &outer)| (id, outer))
            .collect();
        w.u32(inside.len() as u32);
        for (id, outer) in inside {
            w.id(id);
            w.id(outer);
        }

        let popups: Vec<_> = self.popups.keys().take(MAX_ITEMS as usize).copied().collect();
        w.u32(popups.len() as u32);
        for id in popups {
            w.id(id);
        }

        let menus: Vec<_> = self
            .menus
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, &(at, _))| (id, at))
            .collect();
        w.u32(menus.len() as u32);
        for (id, (x, y)) in menus {
            w.id(id);
            w.f32(x);
            w.f32(y);
        }

        let dialogs: Vec<_> = self
            .dialogs
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, state)| (id, state.clicks, state.opening, state.restore))
            .collect();
        w.u32(dialogs.len() as u32);
        for (id, clicks, opening, restore) in dialogs {
            w.id(id);
            w.u32(clicks);
            w.opt_bool(opening);
            match restore {
                Some((restore_id, keyboard)) => {
                    w.bool(true);
                    w.opt_id(restore_id);
                    w.bool(keyboard);
                }
                None => w.bool(false),
            }
        }

        let edits: Vec<_> = self
            .edits
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, (text, _))| (id, text))
            .collect();
        w.u32(edits.len() as u32);
        for (id, text) in edits {
            w.id(id);
            w.string(text);
        }

        match self.text_selection {
            Some((id, cursor)) => {
                w.bool(true);
                w.id(id);
                w.cursor(cursor);
            }
            None => w.bool(false),
        }

        let carets: Vec<_> = self
            .carets
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, &(cursor, _, _))| (id, cursor))
            .collect();
        w.u32(carets.len() as u32);
        for (id, cursor) in carets {
            w.id(id);
            w.cursor(cursor);
        }

        let histories: Vec<_> = self
            .histories
            .iter()
            .take(MAX_ITEMS as usize)
            .map(|(&id, (history, _))| (id, history))
            .collect();
        w.u32(histories.len() as u32);
        for (id, history) in histories {
            w.id(id);
            w.history(history);
        }

        w.bytes
    }

    /// Restores state saved by [`Context::snapshot`]. Returns `false` on malformed or incompatible
    /// bytes, leaving the context unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Context, Theme};
    /// let saved = Context::new(Theme::light()).snapshot();
    /// let mut ctx = Context::new(Theme::light());
    /// assert!(ctx.restore(&saved));
    /// assert!(!ctx.restore(b"not a snapshot"));
    /// ```
    pub fn restore(&mut self, bytes: &[u8]) -> bool {
        let Some(snapshot) = Snapshot::read(bytes) else {
            return false;
        };
        self.apply_snapshot(snapshot);
        true
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.focus = snapshot.focus;
        self.focus_visible = snapshot.focus_visible;

        self.scroll.clear();
        for (id, offset) in snapshot.scroll {
            self.scroll.insert(
                id,
                ScrollState {
                    offset,
                    ..ScrollState::default()
                },
            );
        }

        self.lists.clear();
        for (id, list) in snapshot.lists {
            self.lists.insert(id, ListRows::restore(list));
        }

        self.toggles.clear();
        for (id, on) in snapshot.toggles {
            self.toggles.insert(id, (on, 0));
        }

        self.inside.clear();
        for (id, outer) in snapshot.inside {
            self.inside.insert(id, outer);
        }

        self.popups.clear();
        for id in snapshot.popups {
            self.popups.insert(id, 0);
        }

        self.menus.clear();
        for (id, at) in snapshot.menus {
            self.menus.insert(id, (at, 0));
        }

        self.dialogs.clear();
        for (id, state) in snapshot.dialogs {
            self.dialogs.insert(id, state);
        }

        self.edits.clear();
        for (id, text) in snapshot.edits {
            self.edits.insert(id, (text, 0));
        }

        self.text_selection = snapshot.text_selection;

        self.carets.clear();
        for (id, cursor) in snapshot.carets {
            self.carets.insert(id, (cursor, Rect::default(), 0));
        }

        self.histories.clear();
        for (id, history) in snapshot.histories {
            self.histories.insert(id, (history, 0));
        }

        // Transient state does not cross a reload.
        self.entry_focus = None;
        self.forms.clear();
        self.wraps.clear();
        self.followed = Default::default();
        self.composed.clear();
    }
}

struct Snapshot {
    focus: Option<Id>,
    focus_visible: bool,
    scroll: Vec<(Id, f32)>,
    lists: Vec<(Id, ListRowsSnapshot)>,
    toggles: Vec<(Id, bool)>,
    inside: Vec<(Id, Id)>,
    popups: Vec<Id>,
    menus: Vec<(Id, (f32, f32))>,
    dialogs: Vec<(Id, DialogState)>,
    edits: Vec<(Id, String)>,
    text_selection: Option<(Id, Cursor)>,
    carets: Vec<(Id, Cursor)>,
    histories: Vec<(Id, History)>,
}

impl Snapshot {
    fn read(bytes: &[u8]) -> Option<Snapshot> {
        let mut r = Reader::new(bytes);
        if r.take(MAGIC.len())? != MAGIC || r.u32()? != VERSION {
            return None;
        }
        let focus = r.opt_id()?;
        let focus_visible = r.bool()?;

        let scroll = r.items()?;
        let mut scrolls = Vec::new();
        for _ in 0..scroll {
            let (id, offset) = (r.id()?, r.f32()?);
            if !offset.is_finite() {
                return None;
            }
            scrolls.push((id, offset));
        }

        let lists_count = r.items()?;
        let mut lists = Vec::new();
        for _ in 0..lists_count {
            let id = r.id()?;
            let top = usize::try_from(r.u64()?).ok()?;
            let count = usize::try_from(r.u64()?).ok()?;
            let fixed = r.f32()?;
            if !fixed.is_finite() || top > count || count > MAX_ITEMS as usize {
                return None;
            }
            let key = r.opt_id()?;
            let heights = match r.u8()? {
                0 => None,
                1 => {
                    let estimate = r.f32()?;
                    if !estimate.is_finite() {
                        return None;
                    }
                    let rows_count = r.items()?;
                    let mut rows = Vec::new();
                    for _ in 0..rows_count {
                        let height = r.f32()?;
                        if !height.is_finite() {
                            return None;
                        }
                        rows.push(height);
                    }
                    Some((estimate, rows))
                }
                _ => return None,
            };
            lists.push((
                id,
                ListRowsSnapshot {
                    top,
                    key,
                    fixed,
                    count,
                    heights,
                },
            ));
        }

        let toggles_count = r.items()?;
        let mut toggles = Vec::new();
        for _ in 0..toggles_count {
            toggles.push((r.id()?, r.bool()?));
        }

        let inside_count = r.items()?;
        let mut inside = Vec::new();
        for _ in 0..inside_count {
            inside.push((r.id()?, r.id()?));
        }

        let popups_count = r.items()?;
        let mut popups = Vec::new();
        for _ in 0..popups_count {
            popups.push(r.id()?);
        }

        let menus_count = r.items()?;
        let mut menus = Vec::new();
        for _ in 0..menus_count {
            let (id, x, y) = (r.id()?, r.f32()?, r.f32()?);
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            menus.push((id, (x, y)));
        }

        let dialogs_count = r.items()?;
        let mut dialogs = Vec::new();
        for _ in 0..dialogs_count {
            let id = r.id()?;
            let clicks = r.u32()?;
            let opening = r.opt_bool()?;
            let restore = if r.bool()? {
                let restore_id = r.opt_id()?;
                let restore_keyboard = r.bool()?;
                Some((restore_id, restore_keyboard))
            } else {
                None
            };
            dialogs.push((
                id,
                DialogState {
                    seen: 0,
                    clicks,
                    opening,
                    restore,
                },
            ));
        }

        let edits_count = r.items()?;
        let mut edits = Vec::new();
        for _ in 0..edits_count {
            edits.push((r.id()?, r.string()?));
        }

        let text_selection = if r.bool()? {
            Some((r.id()?, r.cursor()?))
        } else {
            None
        };

        let carets_count = r.items()?;
        let mut carets = Vec::new();
        for _ in 0..carets_count {
            carets.push((r.id()?, r.cursor()?));
        }

        let histories_count = r.items()?;
        let mut histories = Vec::new();
        for _ in 0..histories_count {
            histories.push((r.id()?, r.history()?));
        }

        r.finish()?;
        Some(Snapshot {
            focus,
            focus_visible,
            scroll: scrolls,
            lists,
            toggles,
            inside,
            popups,
            menus,
            dialogs,
            edits,
            text_selection,
            carets,
            histories,
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    fn u64(&mut self) -> Option<u64> {
        let bytes: [u8; 8] = self.take(8)?.try_into().ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    fn f32(&mut self) -> Option<f32> {
        let bytes: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(f32::from_le_bytes(bytes))
    }

    fn items(&mut self) -> Option<u32> {
        let count = self.u32()?;
        (count <= MAX_ITEMS).then_some(count)
    }

    fn id(&mut self) -> Option<Id> {
        Some(Id::from_bits(self.u64()?))
    }

    fn opt_id(&mut self) -> Option<Option<Id>> {
        Some(if self.bool()? { Some(self.id()?) } else { None })
    }

    fn opt_bool(&mut self) -> Option<Option<bool>> {
        Some(if self.bool()? {
            Some(self.bool()?)
        } else {
            None
        })
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u32()?;
        if len > MAX_TEXT {
            return None;
        }
        let bytes = self.take(len as usize)?;
        std::str::from_utf8(bytes).ok().map(str::to_owned)
    }

    fn cursor(&mut self) -> Option<Cursor> {
        let caret = self.u32()? as usize;
        let anchor = self.u32()? as usize;
        let affinity = match self.u8()? {
            0 => Affinity::Before,
            1 => Affinity::After,
            _ => return None,
        };
        Some(Cursor {
            caret,
            anchor,
            affinity,
        })
    }

    fn history(&mut self) -> Option<History> {
        let steps = self.u32()? as usize;
        if steps > STEPS {
            return None;
        }
        let done = self.u32()? as usize;
        if done > steps {
            return None;
        }
        let text = self.u64()?;
        let last = if self.bool()? {
            let age = Duration::from_millis(self.u64()?);
            Some(Instant::now().checked_sub(age).unwrap_or_else(Instant::now))
        } else {
            None
        };
        let mut history = History {
            steps: VecDeque::new(),
            done,
            last,
            text,
        };
        for _ in 0..steps {
            let at = self.u32()? as usize;
            let removed = self.string()?;
            let inserted = self.string()?;
            at.checked_add(inserted.len())?;
            let join = match self.u8()? {
                0 => Join::Typing,
                1 => Join::Deleting,
                2 => Join::Never,
                _ => return None,
            };
            let before = self.cursor()?;
            let after = self.cursor()?;
            history.steps.push_back(Step {
                at,
                removed,
                inserted,
                join,
                before,
                after,
            });
        }
        Some(history)
    }

    fn finish(&self) -> Option<()> {
        (self.pos == self.bytes.len()).then_some(())
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn bool(&mut self, value: bool) {
        self.bytes.push(u8::from(value));
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn id(&mut self, id: Id) {
        self.u64(id.to_bits());
    }

    fn opt_id(&mut self, id: Option<Id>) {
        self.bool(id.is_some());
        if let Some(id) = id {
            self.id(id);
        }
    }

    fn opt_bool(&mut self, value: Option<bool>) {
        self.bool(value.is_some());
        if let Some(value) = value {
            self.bool(value);
        }
    }

    fn string(&mut self, text: &str) {
        let mut len = text.len().min(MAX_TEXT as usize);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        self.u32(len as u32);
        self.bytes.extend_from_slice(&text.as_bytes()[..len]);
    }

    fn cursor(&mut self, cursor: Cursor) {
        self.u32(cursor.caret as u32);
        self.u32(cursor.anchor as u32);
        self.u8(match cursor.affinity {
            Affinity::Before => 0,
            Affinity::After => 1,
        });
    }

    fn history(&mut self, history: &History) {
        let steps = history.steps.len().min(STEPS);
        let done = history.done.min(steps);
        self.u32(steps as u32);
        self.u32(done as u32);
        self.u64(history.text);
        match history.last {
            Some(last) => {
                self.bool(true);
                let elapsed = Instant::now().saturating_duration_since(last);
                self.u64(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
            }
            None => self.bool(false),
        }
        for step in history.steps.iter().take(steps) {
            self.u32(step.at as u32);
            self.string(&step.removed);
            self.string(&step.inserted);
            self.u8(match step.join {
                Join::Typing => 0,
                Join::Deleting => 1,
                Join::Never => 2,
            });
            self.cursor(step.before);
            self.cursor(step.after);
        }
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
}

// Keep IdMap referenced so unused-import lints do not fire when fields change shape.
const _: fn() = || {
    let _: IdMap<Id, ()> = IdMap::default();
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::DialogState;
    use crate::theme::Theme;
    use std::collections::VecDeque;

    fn id(bits: u64) -> Id {
        Id::from_bits(bits)
    }

    #[test]
    fn snapshot_round_trips_persistent_state() {
        let mut ctx = Context::new(Theme::light());
        let focus = id(11);
        let scroll = id(22);
        let list = id(23);
        let toggle = id(33);
        let popup = id(44);
        let menu = id(55);
        let dialog = id(66);
        let selection = id(77);
        let caret = id(88);
        let history = id(99);
        ctx.focus = Some(focus);
        ctx.focus_visible = true;
        ctx.scroll.insert(
            scroll,
            ScrollState {
                offset: 42.5,
                ..ScrollState::default()
            },
        );
        ctx.lists.insert(
            list,
            ListRows::restore(ListRowsSnapshot {
                top: 2,
                key: Some(id(3)),
                fixed: 24.0,
                count: 5,
                heights: Some((20.0, vec![30.0, -1.0, 18.5])),
            }),
        );
        ctx.toggles.insert(toggle, (true, 5));
        ctx.popups.insert(popup, 7);
        ctx.menus.insert(menu, ((12.0, 34.0), 8));
        ctx.dialogs.insert(
            dialog,
            DialogState {
                seen: 9,
                clicks: 3,
                opening: Some(true),
                restore: Some((Some(id(5)), true)),
            },
        );
        let empty_dialog = id(67);
        ctx.dialogs.insert(
            empty_dialog,
            DialogState {
                seen: 9,
                clicks: 0,
                opening: Some(false),
                restore: Some((None, false)),
            },
        );
        let inner = id(34);
        let edit = id(46);
        ctx.inside.insert(inner, toggle);
        ctx.edits.insert(edit, ("12.".into(), 9));
        ctx.text_selection = Some((selection, Cursor::span(2, 5)));
        ctx.carets.insert(caret, (Cursor::at(3), Rect::default(), 7));
        ctx.histories.insert(
            history,
            (
                History {
                    steps: VecDeque::from([Step {
                        at: 1,
                        removed: "a".into(),
                        inserted: "bc".into(),
                        join: Join::Typing,
                        before: Cursor::at(1),
                        after: Cursor::at(3),
                    }]),
                    done: 1,
                    last: Some(Instant::now()),
                    text: 12345,
                },
                9,
            ),
        );

        let bytes = ctx.snapshot();
        let mut restored = Context::new(Theme::dark());
        assert!(restored.restore(&bytes));

        assert_eq!(restored.focus, Some(focus));
        assert!(restored.focus_visible);
        assert_eq!(restored.scroll.get(&scroll).map(|s| s.offset), Some(42.5));
        let list_state = restored.lists.get(&list).expect("list restored").snapshot();
        assert_eq!(list_state.top, 2);
        assert_eq!(list_state.key, Some(id(3)));
        assert_eq!(list_state.count, 5);
        assert_eq!(
            list_state.heights.as_ref().map(|(estimate, _)| *estimate),
            Some(20.0)
        );
        assert_eq!(
            list_state.heights.as_ref().map(|(_, rows)| rows.clone()),
            Some(vec![30.0, -1.0, 18.5])
        );
        assert_eq!(restored.toggles.get(&toggle).map(|&(on, _)| on), Some(true));
        assert!(restored.popups.contains_key(&popup));
        assert_eq!(
            restored.menus.get(&menu).map(|&(at, _)| at),
            Some((12.0, 34.0))
        );
        let dialog_state = restored.dialogs.get(&dialog).expect("dialog restored");
        assert_eq!(dialog_state.clicks, 3);
        assert_eq!(dialog_state.opening, Some(true));
        assert_eq!(dialog_state.restore, Some((Some(id(5)), true)));
        let empty_state = restored.dialogs.get(&empty_dialog).expect("empty dialog restored");
        assert_eq!(empty_state.restore, Some((None, false)));
        assert_eq!(restored.inside.get(&inner), Some(&toggle));
        assert_eq!(
            restored.edits.get(&edit).map(|(text, _)| text.as_str()),
            Some("12.")
        );
        assert_eq!(
            restored.text_selection,
            Some((selection, Cursor::span(2, 5)))
        );
        assert_eq!(
            restored.carets.get(&caret).map(|&(cursor, _, _)| cursor),
            Some(Cursor::at(3))
        );
        let history_state = restored.histories.get(&history).expect("history restored");
        assert_eq!(history_state.0.steps.len(), 1);
        assert_eq!(history_state.0.steps[0].inserted, "bc");
        assert_eq!(history_state.0.done, 1);
        assert!(history_state.0.last.is_some());
    }

    #[test]
    fn malformed_snapshots_are_rejected_without_changes() {
        let mut ctx = Context::new(Theme::light());
        ctx.focus = Some(id(7));
        let before = ctx.snapshot();
        assert!(!ctx.restore(b""));
        assert!(!ctx.restore(b"not a snapshot"));
        assert!(!ctx.restore(&before[..before.len() / 2]));
        assert_eq!(ctx.focus, Some(id(7)));
        let mut wrong_version = before.clone();
        wrong_version[8..12].copy_from_slice(&99u32.to_le_bytes());
        assert!(!ctx.restore(&wrong_version));
        assert_eq!(ctx.focus, Some(id(7)));
    }

    #[test]
    fn snapshot_of_empty_context_is_valid() {
        let ctx = Context::new(Theme::light());
        assert!(!ctx.snapshot().is_empty());
        let mut restored = Context::new(Theme::dark());
        assert!(restored.restore(&ctx.snapshot()));
    }

    struct Blank;
    impl crate::App for Blank {
        fn ui(&mut self, _: &mut crate::Ui<'_>) {}
    }

    #[test]
    fn state_for_widgets_no_longer_present_is_pruned_by_the_next_frame() {
        let (scroll, list, toggle, popup, menu) = (id(22), id(23), id(33), id(44), id(55));
        let mut source = Context::new(Theme::light());
        source.scroll.insert(
            scroll,
            ScrollState {
                offset: 10.0,
                ..ScrollState::default()
            },
        );
        source.lists.insert(
            list,
            ListRows::restore(ListRowsSnapshot {
                top: 1,
                key: None,
                fixed: 20.0,
                count: 4,
                heights: None,
            }),
        );
        source.toggles.insert(toggle, (true, 1));
        source.popups.insert(popup, 1);
        source.menus.insert(menu, ((1.0, 2.0), 1));
        let bytes = source.snapshot();

        let mut ctx = Context::new(Theme::light());
        assert!(ctx.restore(&bytes));
        let mut target = crate::Offscreen::new(100.0, 80.0, 1.0).expect("target");
        let mut app = Blank;
        ctx.frame(&mut target, &mut app);

        assert!(!ctx.scroll.contains_key(&scroll));
        assert!(!ctx.lists.contains_key(&list));
        assert!(!ctx.toggles.contains_key(&toggle));
        assert!(!ctx.popups.contains_key(&popup));
        assert!(!ctx.menus.contains_key(&menu));
        assert_eq!(ctx.scroll.len(), 0);
        assert_eq!(ctx.lists.len(), 0);
        assert_eq!(ctx.toggles.len(), 0);
        assert_eq!(ctx.popups.len(), 0);
        assert_eq!(ctx.menus.len(), 0);
    }
}
