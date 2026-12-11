//! Clicks, focus, editing, scroll limits and list virtualization.

use std::time::Duration;

use cpui::accesskit::Role;
use cpui::{App, Edges, Key, Place, Rect, Style, TableColumn, Theme, Ui};
use cpui_test::{Harness, Setup};

use crate::common::{harness, rect_center, sized};

/// Runs `app` in the 600 × 400 window these tests are written for.
fn window<A: App>(app: A) -> Harness<A> {
    sized(app, 600.0, 400.0)
}

/// The same with transitions on, for scrolling that glides.
fn gliding<A: App>(app: A) -> Harness<A> {
    Harness::with(Setup::new().size(600, 400).motion(true), app)
}

/// Draws the frame `ms` after the one `since` stood for, with the input set by `input`.
fn frame_at<A: App>(
    d: &mut Harness<A>,
    since: &mut u64,
    ms: u64,
    input: impl FnOnce(&mut cpui::Input),
) {
    // The frames before it come first, so that the input arrives with the one at `ms`.
    let step = (ms - *since).min(16);
    d.advance(Duration::from_millis(ms - *since - step));
    input(&mut d.ctx.input);
    d.advance(Duration::from_millis(step));
    *since = ms;
}

#[derive(Default)]
struct Form {
    clicks: u32,
    name: String,
    submitted: u32,
    button: Rect,
    input: Rect,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).gap(10.0).w_fill()).children(|ui| {
            let r = ui.button("按钮").response();
            self.button = r.rect();
            self.clicks += u32::from(r.clicked());
            let r = ui.text_input(&mut self.name).placeholder("名字").response();
            self.input = r.rect();
            self.submitted += u32::from(r.submitted());
        });
    }
}

#[test]
fn click_counts_once_and_needs_release_on_target() {
    let mut d = window(Form::default());
    d.frame();
    d.frame();
    let at = rect_center(d.app.button);
    d.click_at(at);
    d.frame();
    assert_eq!(d.app.clicks, 1);

    d.press_at(at);
    d.release_at((590.0, 390.0));
    assert_eq!(d.app.clicks, 1);
}

#[test]
fn input_takes_focus_and_edits_by_grapheme() {
    let mut d = window(Form::default());
    d.frame();
    d.frame();
    let at = rect_center(d.app.input);
    d.click_at(at);

    d.ctx.input.text.push_str("ab👍🏽c");
    let out = d.frame();
    assert!(out.ime, "ime is enabled while focused");
    assert!(out.ime_area.is_some());
    assert_eq!(d.app.name, "ab👍🏽c");

    // Backspace deletes a whole grapheme cluster.
    d.ctx.input.keys.extend([Key::Left, Key::Backspace]);
    d.frame();
    assert_eq!(d.app.name, "abc");
    d.ctx.input.text.push('中');
    d.frame();
    assert_eq!(d.app.name, "ab中c");

    d.ctx.input.keys.push(Key::Enter);
    d.frame();
    assert_eq!(d.app.submitted, 1);

    d.ctx.input.keys.push(Key::Escape);
    d.frame();
    assert!(!d.frame().ime, "escape releases focus");
}

#[test]
fn clicking_elsewhere_drops_focus() {
    let mut d = window(Form::default());
    d.frame();
    d.frame();
    let at = rect_center(d.app.input);
    d.click_at(at);
    assert!(d.frame().ime);
    d.click_at((590.0, 390.0));
    assert!(!d.frame().ime);
    d.ctx.input.text.push('x');
    d.frame();
    assert_eq!(d.app.name, "", "typing is ignored without focus");
}

/// A touch tap presses and releases in one frame, then the finger leaves.
fn tap(d: &mut Harness<Form>, at: (f32, f32)) -> bool {
    d.ctx.input.pointer = Some(at);
    (d.ctx.input.pressed, d.ctx.input.released) = (true, true);
    d.frame();
    d.ctx.input.pointer = None;
    d.frame().ime
}

#[test]
fn tapping_elsewhere_drops_focus() {
    let mut d = window(Form::default());
    d.frame();
    d.frame();
    let at = rect_center(d.app.input);
    assert!(tap(&mut d, at));
    assert!(!tap(&mut d, (590.0, 390.0)));
}

struct Rows {
    count: usize,
    built: Vec<usize>,
    /// How far the list is scrolled.
    offset: f32,
}

impl App for Rows {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let built = &mut self.built;
        let list = ui.list(self.count).row_height(20.0).style(Style::column().fill());
        let list = list.show(|ui, i| {
            built.push(i);
            ui.text(format_args!("第 {i} 行"));
        });
        self.offset = ui.scroll_offset(&list);
    }
}

#[test]
fn virtual_list_builds_only_visible_rows_and_clamps_scroll() {
    let mut d = window(Rows {
        count: 100_000,
        built: Vec::new(),
        offset: 0.0,
    });
    d.frame();
    d.frame();
    // 20 rows fit; one more is partly visible.
    assert_eq!(d.app.built.first(), Some(&0));
    assert!(d.app.built.len() <= 22, "built {} rows", d.app.built.len());

    d.ctx.input.pointer = Some((100.0, 100.0));
    d.ctx.input.scroll = 20.0 * 50_000.0;
    d.frame();
    d.frame();
    assert_eq!(d.app.built.first(), Some(&50_000));

    d.ctx.input.scroll = 1.0e9;
    d.frame();
    d.frame();
    assert_eq!(d.app.built.last(), Some(&99_999));
    assert!(d.app.built.len() <= 22);

    d.ctx.input.scroll = -1.0e9;
    d.frame();
    d.frame();
    assert_eq!(d.app.built.first(), Some(&0));
}

/// A list of buttons that scrolls to `jump` when set, every pass while `keep` is.
struct Jump {
    built: Vec<usize>,
    jump: Option<usize>,
    keep: bool,
}

impl App for Jump {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let built = &mut self.built;
        let list = ui.list(100_000).row_height(32.0).style(Style::column().fill()).show(|ui, i| {
            built.push(i);
            ui.button(format_args!("Row {i}"));
        });
        if let Some(row) = self.jump {
            ui.scroll_to_row(&list, row);
            self.jump = self.jump.filter(|_| self.keep);
        }
    }
}

/// The top and bottom of the button labelled `label`.
fn extent<A: App>(d: &Harness<A>, label: &str) -> (f32, f32) {
    let rect = d.get(Role::Button, label).rect();
    (rect.y, rect.bottom())
}

#[test]
fn scroll_to_row_shows_a_far_row_and_builds_only_rows_near_it() {
    let mut d = window(Jump {
        built: Vec::new(),
        jump: None,
        keep: false,
    });
    d.frame();
    d.frame();

    // Below the view: the row ends at the bottom, in the same frame.
    d.app.jump = Some(90_000);
    d.frame();
    assert!(d.app.built.contains(&90_000), "built {:?}", d.app.built);
    assert!(d.app.built.len() <= 15, "built {} rows", d.app.built.len());
    let (top, bottom) = extent(&d, "Row 90000");
    assert!(
        top >= 0.0 && (bottom - 400.0).abs() < 0.5,
        "{top}..{bottom}"
    );

    // Already in view: nothing moves. Kept in view every pass, the window idles.
    let first = d.app.built[0];
    (d.app.jump, d.app.keep) = (Some(89_995), true);
    d.frame();
    assert!(!d.frame().repaint);
    assert_eq!(d.app.built[0], first);
    (d.app.jump, d.app.keep) = (None, false);

    // Above the view: the row starts at the top.
    d.app.jump = Some(10);
    d.frame();
    assert_eq!(d.app.built.first(), Some(&10));
    assert_eq!(extent(&d, "Row 10").0, 0.0);

    // Past the end: the last row.
    d.app.jump = Some(usize::MAX);
    d.frame();
    assert_eq!(d.app.built.last(), Some(&99_999));
    let (_, bottom) = extent(&d, "Row 99999");
    assert!((bottom - 400.0).abs() < 0.5, "{bottom}");
}

/// A 200 high list of messages of one to four lines each, keyed by their number; or of rows of one
/// height, if `fixed`.
#[derive(Default)]
struct Chat {
    ids: Vec<u64>,
    stick: bool,
    fixed: bool,
    /// An estimate of a few pixels, far short of what the rows take.
    short: bool,
    jump: Option<usize>,
    offset: Option<f32>,
    /// A place to put at the top once, or every pass while `keep` is set.
    place: Option<(usize, f32)>,
    keep: bool,
    /// The place read.
    top: (usize, f32),
    built: usize,
}

impl App for Chat {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (ids, built) = (&self.ids, &mut self.built);
        *built = 0;
        let mut list = ui.list(ids.len()).h(200);
        list = if self.fixed {
            list.row_height(20)
        } else {
            list.estimated_row_height(if self.short { 2 } else { 20 })
        };
        if self.stick {
            list = list.stick_to_end();
        }
        let list = list.row_key(|row| ids[row]).show(|ui, row| {
            *built += 1;
            let more = "\n…".repeat(ids[row] as usize % 4);
            ui.text(format_args!("{}{more}", ids[row]));
        });
        if let Some(row) = self.jump.take() {
            ui.scroll_to_row(&list, row);
        }
        if let Some(offset) = self.offset.take() {
            ui.set_scroll_offset(&list, offset);
        }
        if let Some((row, offset)) = self.place {
            ui.set_top_row(&list, row, offset);
            self.place = self.place.filter(|_| self.keep);
        }
        self.top = ui.top_row(&list);
    }
}

/// The built messages: number, node, top and bottom.
fn messages(d: &Harness<Chat>) -> Vec<(u64, cpui::accesskit::NodeId, f64, f64)> {
    let nodes = d.ctx.accessibility().nodes.into_iter();
    let message = nodes.filter_map(|(node, n)| {
        let number = n.value()?.lines().next()?.parse().ok()?;
        let bounds = n.bounds()?;
        Some((number, node, bounds.y0, bounds.y1))
    });
    message.collect()
}

fn message(d: &Harness<Chat>, number: u64) -> Option<(cpui::accesskit::NodeId, f64, f64)> {
    let found = messages(d).into_iter().find(|m| m.0 == number);
    found.map(|(_, node, top, bottom)| (node, top, bottom))
}

#[test]
fn rows_of_their_own_heights_scroll_as_far_as_asked() {
    let mut d = harness(Chat {
        ids: (0..10_000).collect(),
        ..Chat::default()
    });
    assert!(d.app.built <= 12, "built {} rows", d.app.built);
    let (one, two) = (message(&d, 1).unwrap(), message(&d, 2).unwrap());
    assert_eq!(one.2, two.1, "rows touch");
    assert!(two.2 - two.1 > one.2 - one.1, "each as tall as its text");

    d.app.jump = Some(5000);
    d.frame();
    assert_eq!(message(&d, 5000).unwrap().2, 200.0);

    // Up over rows never measured: what is in view moves by just as much.
    for step in 0..20 {
        let seen = messages(&d).into_iter().find(|m| m.2 >= 0.0).unwrap();
        (d.ctx.input.pointer, d.ctx.input.scroll) = (Some((50.0, 100.0)), -15.0);
        d.frame();
        let top = message(&d, seen.0).unwrap().1;
        assert!((top - seen.2 - 15.0).abs() < 0.5, "step {step}: {top}");
    }
    d.app.offset = Some(f32::MAX);
    d.frame();
    assert_eq!(message(&d, 9999).unwrap().2, 200.0, "the end");

    // Sticking to its end, it starts there and follows what is added.
    let mut d = harness(Chat {
        ids: (0..100).collect(),
        stick: true,
        ..Chat::default()
    });
    d.frame();
    d.app.ids.push(103);
    d.frame();
    assert_eq!(message(&d, 103).unwrap().2, 200.0);
}

#[test]
fn a_keyed_list_keeps_its_place_as_rows_come_and_go_above() {
    for stick in [false, true] {
        let mut d = harness(Chat {
            ids: (1000..1300).collect(),
            stick,
            ..Chat::default()
        });
        d.app.jump = Some(100);
        d.frame();
        // The same node in the same place, so what a row holds went with it.
        let before = message(&d, 1100);
        assert!(before.is_some());
        d.app.ids.splice(0..0, 950..1000);
        d.frame();
        assert_eq!(message(&d, 1100), before, "added above, stick: {stick}");
        d.app.ids.drain(..80);
        d.frame();
        assert_eq!(message(&d, 1100), before, "removed above, stick: {stick}");

        // At the start, only a list sticking to its end holds on to the rows it showed.
        d.app.offset = Some(0.0);
        d.frame();
        d.app.ids.splice(0..0, 1025..1030);
        d.frame();
        let top = if stick { 1030 } else { 1025 };
        assert_eq!(message(&d, top).unwrap().1, 0.0, "stick: {stick}");
    }
}

#[test]
fn a_list_reopens_at_the_row_it_was_left_at() {
    for (fixed, stick, short) in [
        (false, false, false),
        (false, true, true),
        (true, false, false),
    ] {
        let chat = || Chat {
            ids: (0..100).collect(),
            fixed,
            stick,
            short,
            ..Chat::default()
        };
        let mut d = harness(chat());
        // Near the end, where estimates fall shortest of the content below.
        d.app.jump = Some(90);
        assert!(!d.frame().repaint, "fixed: {fixed}, stick: {stick}");
        (d.ctx.input.pointer, d.ctx.input.scroll) = (Some((50.0, 100.0)), -7.0);
        d.frame();
        let left = d.app.top;
        let seen = message(&d, left.0 as u64).unwrap().1;

        // In a list that has measured none of the rows above, and all within one frame.
        let mut d = harness(chat());
        d.app.place = Some(left);
        assert!(!d.frame().repaint, "fixed: {fixed}, stick: {stick}");
        assert_eq!(d.app.top.0, left.0, "fixed: {fixed}, stick: {stick}");
        assert!(
            (d.app.top.1 - left.1).abs() < 0.5,
            "{:?} {left:?}",
            d.app.top
        );
        assert_eq!(message(&d, left.0 as u64).unwrap().1, seen);

        // Past what the content allows, it stops at the end, and asked every pass it idles.
        (d.app.place, d.app.keep) = (Some((usize::MAX, 0.0)), true);
        assert!(!d.frame().repaint, "fixed: {fixed}, stick: {stick}");
        assert!(!d.frame().repaint, "fixed: {fixed}, stick: {stick}");
        assert!(message(&d, 99).is_some_and(|m| m.2 <= 200.0));
        d.app.ids.clear();
        d.frame();
        assert!(!d.frame().repaint, "empty, fixed: {fixed}");
    }
}

#[test]
fn a_row_taller_than_the_view_shows_its_top_when_revealed() {
    /// Rows 32 high in a view less than that, as a table with a row selected or a list scrolled
    /// to a row.
    struct Tall {
        table: bool,
        row: Option<usize>,
    }
    impl App for Tall {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.table {
                let columns = [TableColumn::new("Name")];
                let table = ui.table(&columns, 5).row_height(32).h(56);
                table.selected(&mut self.row).show(|row, i| {
                    row.text(format_args!("Row {i}"));
                });
            } else {
                let list = ui.list(5).row_height(32).h(24).show(|ui, i| {
                    ui.text(format_args!("Row {i}"));
                });
                if let Some(row) = self.row.take() {
                    ui.scroll_to_row(&list, row);
                }
            }
        }
    }
    for table in [true, false] {
        let mut d = harness(Tall { table, row: None });
        let top = |d: &Harness<Tall>, label: &str| {
            (d.ctx.accessibility().nodes.into_iter())
                .find(|(_, n)| n.label() == Some(label) || n.value() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .map(|b| b.y0)
        };
        let start = top(&d, "Row 0").unwrap();
        d.app.row = Some(2);
        d.frame();
        d.frame();
        assert_eq!(top(&d, "Row 2"), Some(start), "table: {table}");
    }
}
#[test]
fn scroll_into_view_shows_a_widget_without_focusing_it() {
    struct Items {
        reveal: Option<usize>,
    }
    impl App for Items {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w_fill().h(100).children(|ui| {
                for n in 0..20 {
                    let item = ui.button(format_args!("Item {n}")).response();
                    if self.reveal == Some(n) {
                        ui.scroll_into_view(&item);
                    }
                }
            });
            self.reveal = None;
        }
    }
    let mut d = window(Items { reveal: None });
    d.frame();
    let (top, _) = extent(&d, "Item 15");
    assert!(top > 100.0, "starts below the area: {top}");

    d.app.reveal = Some(15);
    d.frame();
    let (top, bottom) = extent(&d, "Item 15");
    assert!(top >= 0.0 && bottom <= 100.0, "{top}..{bottom}");
    assert_eq!(d.focused(), None, "the item is not focused");
}

/// A long list under the pointer, scrolled by touch and wheel in frames 16 ms apart.
fn flick() -> Harness<Rows> {
    let rows = Rows {
        count: 1000,
        built: Vec::new(),
        offset: 0.0,
    };
    let mut f = gliding(rows);
    f.ctx.input.pointer = Some((100.0, 100.0));
    f
}

trait Flick {
    fn step(&mut self) -> bool;
    fn flick(&mut self, step: f32, steps: usize);
    fn first_row(&self) -> usize;
}

impl Flick for Harness<Rows> {
    /// Draws the frame 16 ms on; returns whether more are needed.
    fn step(&mut self) -> bool {
        self.advance(Duration::from_millis(16)).repaint
    }

    /// Drags the list `step` per frame for `steps` frames, then releases.
    fn flick(&mut self, step: f32, steps: usize) {
        self.ctx.input.down = true;
        for _ in 0..steps {
            (self.ctx.input.scroll, self.ctx.input.touch_scroll) = (step, true);
            self.step();
        }
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
    }

    /// The row at the top of the list as drawn, on whole pixels.
    fn first_row(&self) -> usize {
        (self.app.offset.round() / 20.0) as usize
    }
}

#[test]
fn flick_keeps_scrolling_then_stops() {
    let mut f = flick();
    f.flick(16.0, 10);
    assert!(f.step());
    let released_at = f.first_row();
    f.settle();
    // Released at about 1000 px/s after 160 px, it glides about 475 px more (20 px rows).
    assert!(released_at < 10, "{released_at}");
    assert!((25..40).contains(&f.first_row()), "{}", f.first_row());
}

#[test]
fn touching_again_catches_the_fling() {
    let mut f = flick();
    f.flick(16.0, 10);
    for _ in 0..5 {
        f.step();
    }
    f.ctx.input.pressed = true;
    assert!(!f.step(), "no fling after a press");
    let caught_at = f.first_row();
    f.step();
    assert_eq!(f.first_row(), caught_at);
}

#[test]
fn wheel_notches_glide_and_a_press_stops_them_where_they_are() {
    let mut f = flick();
    let notches = |f: &mut Harness<Rows>, count: f32| {
        (f.ctx.input.scroll, f.ctx.input.scroll_notches) = (count * 40.0, true);
        f.step()
    };
    // Five notches of 40 px over 20 px rows, arriving as the frame starts: none of the way yet,
    // then part of it, then all of it.
    assert!(notches(&mut f, 5.0), "frames follow");
    assert_eq!(f.first_row(), 0);
    f.step();
    assert!((1..10).contains(&f.first_row()), "{}", f.first_row());
    f.settle();
    assert_eq!(f.first_row(), 10);
    // Notches the same way while gliding add up; ones that came a while before the frame are
    // part of the way already. After a pause, they start over at full speed.
    f.advance(Duration::from_millis(500));
    let frame = f.ctx.input.time.unwrap() + Duration::from_millis(16);
    f.ctx.input.scroll_at = Some(frame - Duration::from_millis(40));
    notches(&mut f, 5.0);
    assert!(f.first_row() > 10, "{}", f.first_row());
    notches(&mut f, 5.0);
    f.settle();
    assert_eq!(f.first_row(), 30);
    // A press stops the glide where it is.
    notches(&mut f, 5.0);
    f.ctx.input.pressed = true;
    f.step();
    let pressed_at = f.first_row();
    f.ctx.input.released = true;
    f.settle();
    assert!(
        pressed_at < 40 && f.first_row() == pressed_at,
        "{pressed_at}"
    );
    // With motion off, a notch scrolls at once.
    f.ctx.set_theme(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let before = f.first_row();
    notches(&mut f, 5.0);
    assert_eq!(f.first_row(), before + 10);
}

#[test]
fn fling_stops_at_the_edge() {
    let mut f = flick();
    f.flick(-16.0, 10);
    f.step();
    assert!(!f.step(), "nothing to fling past the top");
    assert_eq!(f.first_row(), 0);
}

/// A page with a scroll area in it, as offsets (page, inner) after the last layout.
#[derive(Default)]
struct Nested {
    offsets: (f32, f32),
}

impl App for Nested {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut inner = None;
        let (_, page) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
            let area = ui.scroll().w_fill().h(100).children_with_response(|ui| {
                for i in 0..20 {
                    ui.text(format_args!("Inner {i}"));
                }
            });
            inner = Some(area.1);
            for i in 0..30 {
                ui.text(format_args!("Page {i}"));
            }
        });
        self.offsets = (ui.scroll_offset(&page), ui.scroll_offset(&inner.unwrap()));
    }
}

#[test]
fn a_gesture_keeps_to_its_area_and_the_next_one_at_its_edge_moves_the_area_around() {
    let (mut d, mut since) = (gliding(Nested::default()), 0);
    let mut at = |ms: u64, scroll: f32, touch: bool| {
        frame_at(&mut d, &mut since, ms, |input| {
            input.pointer = Some((50.0, 30.0));
            (input.scroll, input.touch_scroll, input.down) = (scroll, touch, touch);
            // The finger lifts in the frame after it moved, and later touches the trackpad again.
            input.released = !touch && ms == 64;
            input.scroll_began = ms == 864;
        });
        d.app.offsets
    };
    at(0, 0.0, false);
    // A drag past the inner area's end stops there, and its fling does not carry on outside.
    for ms in [16, 32, 48] {
        at(ms, 150.0, true);
    }
    at(64, 0.0, false);
    let (page, inner) = at(400, 0.0, false);
    assert!(page == 0.0 && inner > 200.0, "{page} {inner}");
    // After a pause, a new gesture moves the page, and keeps to it even back past where it
    // started.
    at(800, 50.0, false);
    assert_eq!(at(816, 0.0, false), (50.0, inner));
    at(832, -400.0, false);
    assert_eq!(at(848, 0.0, false), (0.0, inner));
    // A finger touching the trackpad starts the next one at once, in the innermost area with
    // room again.
    at(864, -50.0, false);
    assert_eq!(at(880, 0.0, false), (0.0, inner - 50.0));
}

/// A sheet larger than its area both ways, as offsets (across, down) after the last layout.
#[derive(Default)]
struct Sheet {
    offsets: (f32, f32),
}

impl App for Sheet {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, sheet) = ui.scroll().both_axes().w(200).h(100).children_with_response(|ui| {
            for row in 0..30 {
                ui.row().children(|ui| {
                    for column in 0..10 {
                        ui.text(format_args!("{row}:{column}")).w(60);
                    }
                });
            }
        });
        self.offsets = (ui.scroll_offset_x(&sheet), ui.scroll_offset(&sheet));
    }
}

#[test]
fn an_area_scrolling_both_ways_moves_and_flings_diagonally() {
    let (mut d, mut since) = (gliding(Sheet::default()), 0);
    let mut at = |ms: u64, (dx, dy): (f32, f32), touch: bool| {
        frame_at(&mut d, &mut since, ms, |input| {
            input.pointer = Some((100.0, 50.0));
            (input.scroll_x, input.scroll) = (dx, dy);
            (input.touch_scroll, input.down) = (touch, touch);
            input.released = !touch && ms == 112;
        });
        d.app.offsets
    };
    at(0, (0.0, 0.0), false);
    at(16, (40.0, 30.0), false);
    assert_eq!(at(32, (0.0, 0.0), false), (40.0, 30.0));
    // A finger moves it both ways at once, and it glides on both ways after the lift.
    for ms in [48, 64, 80, 96] {
        at(ms, (8.0, 6.0), true);
    }
    let lifted = at(112, (0.0, 0.0), false);
    let (x, y) = at(200, (0.0, 0.0), false);
    assert!(
        lifted.0 >= 72.0 && x > lifted.0 && y > lifted.1,
        "{lifted:?} {x} {y}"
    );
}

/// A page that scrolls, with a canvas taking pinches at its top left.
#[derive(Default)]
struct Zoomable {
    pinch: Option<cpui::Pinch>,
    page: f32,
}

impl App for Zoomable {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut canvas = None;
        let (_, page) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
            canvas = Some(ui.canvas(100, 100).paint(|_| {}));
            for i in 0..30 {
                ui.text(format_args!("Line {i}"));
            }
        });
        self.pinch = ui.pinch_on(&canvas.unwrap());
        self.page = ui.scroll_offset(&page);
    }
}

#[test]
fn command_with_the_wheel_pinches_a_widget_taking_pinches_and_scrolls_elsewhere() {
    let mut d = window(Zoomable::default());
    d.frame();
    d.frame();
    let wheel = |d: &mut Harness<Zoomable>, at: (f32, f32), scroll: f32| {
        (d.ctx.input.pointer, d.ctx.input.command, d.ctx.input.scroll) = (Some(at), true, scroll);
        d.frame();
    };
    // Down over the canvas zooms out about the pointer, from the canvas's top left, and does not
    // scroll.
    wheel(&mut d, (50.0, 40.0), 40.0);
    let pinch = d.app.pinch.unwrap();
    assert!(
        (pinch.factor - (-0.2f32).exp()).abs() < 1e-5,
        "{}",
        pinch.factor
    );
    assert_eq!((pinch.center, d.app.page), ((50.0, 40.0), 0.0));
    // Away from it, the page scrolls.
    wheel(&mut d, (300.0, 40.0), 40.0);
    assert_eq!((d.app.pinch, d.app.page), (None, 40.0));
}

#[derive(Default)]
struct Layers {
    menu_open: bool,
    scrim: bool,
    menu_clicks: u32,
    base_clicks: u32,
    menu: Rect,
}

impl App for Layers {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).w_fill()).children(|ui| {
            let anchor = Rect::new(20.0, 20.0, 100.0, 30.0);
            if self.menu_open {
                ui.overlay(Place::Below(anchor)).style(Style::column()).children(|ui| {
                    let r = ui.button("浮层按钮").response();
                    self.menu = r.rect();
                    self.menu_clicks += u32::from(r.clicked());
                });
            }
            // The overlay is above, though the button below is declared later.
            ui.container(Style::column().padding(Edges::xy(0.0, 34.0))).children(|ui| {
                self.base_clicks += u32::from(ui.button("底层按钮").clicked());
            });
            if self.scrim {
                ui.overlay(Place::Fill).style(Style::default()).children(|_| {});
            }
        });
    }
}

#[test]
fn overlays_receive_the_pointer_before_the_base_layer() {
    let mut d = window(Layers {
        menu_open: true,
        ..Layers::default()
    });
    d.frame();
    d.frame();
    let at = rect_center(d.app.menu);
    d.click_at(at);
    assert_eq!((d.app.menu_clicks, d.app.base_clicks), (1, 0));

    // An empty full-window overlay blocks everything below, like a dialog scrim.
    d.app.scrim = true;
    d.frame();
    d.click_at(at);
    assert_eq!((d.app.menu_clicks, d.app.base_clicks), (1, 0));
}

#[test]
fn a_release_and_the_next_press_in_one_frame_count_as_two_clicks() {
    let mut d = window(Form::default());
    d.frame();
    let at = rect_center(d.app.button);
    d.ctx.input.pointer = Some(at);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    (d.ctx.input.released, d.ctx.input.pressed, d.ctx.input.down) = (true, true, true);
    d.frame();
    assert_eq!(d.app.clicks, 1);
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    assert_eq!(d.app.clicks, 2);
}

#[test]
fn a_press_and_release_in_one_frame_is_one_click() {
    let mut d = window(Form::default());
    d.frame();
    d.ctx.input.pointer = Some(rect_center(d.app.button));
    (d.ctx.input.pressed, d.ctx.input.released) = (true, true);
    d.frame();
    assert_eq!(d.app.clicks, 1);
}

#[test]
fn focusing_the_focused_widget_every_frame_lets_the_window_idle() {
    #[derive(Default)]
    struct Palette {
        query: String,
        passes: u32,
    }
    impl App for Palette {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.passes += 1;
            let search = ui.text_input(&mut self.query).response();
            ui.focus(&search);
        }
    }
    // Focus ring motion would request redraws itself.
    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let mut d = Harness::with(Setup::new().size(600, 400).theme(theme), Palette::default());
    d.frame();
    let before = d.app.passes;
    let output = d.frame();
    assert_eq!(d.app.passes, before + 1, "an idle frame builds once");
    assert!(!output.repaint);
}

/// A later area with the same id starts at the top.
#[test]
fn a_scroll_area_that_disappears_forgets_its_offset() {
    struct Pages {
        shown: bool,
        first: Rect,
    }
    impl App for Pages {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.shown {
                ui.scroll().h(100).children(|ui| {
                    for i in 0..40 {
                        let r = ui.button(format_args!("第 {i} 项")).response();
                        if i == 0 {
                            self.first = r.rect();
                        }
                    }
                });
            }
        }
    }
    let mut d = window(Pages {
        shown: true,
        first: Rect::default(),
    });
    d.frame();
    let top = d.app.first.y;
    d.ctx.input.pointer = Some((20.0, 50.0));
    d.ctx.input.scroll = 300.0;
    d.frame();
    d.frame();
    assert!(d.app.first.y < top, "has scrolled");
    d.app.shown = false;
    d.frame();
    d.app.shown = true;
    d.frame();
    d.frame();
    assert_eq!(d.app.first.y, top, "starts from the top when it reappears");
}

#[test]
fn scrolling_a_page_with_a_nested_scroll_area_builds_once_per_frame() {
    #[derive(Default)]
    struct Page {
        passes: u32,
        inner_y: f32,
    }
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.passes += 1;
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.scroll().w_fill().h(120).children(|ui| {
                        self.inner_y = ui.button("Inner").response().rect().y;
                        for i in 0..20 {
                            ui.text(format_args!("Inner {i}"));
                        }
                    });
                    for i in 0..30 {
                        ui.text(format_args!("Row {i}"));
                    }
                });
            });
        }
    }

    let mut d = window(Page::default());
    d.frame();
    d.frame();
    let top = d.app.inner_y;
    // Moving the inner area is no layout change.
    for step in 0..3 {
        let passes = d.app.passes;
        (d.ctx.input.pointer, d.ctx.input.scroll) = (Some((20.0, 300.0)), 25.0);
        d.frame();
        assert_eq!(d.app.passes, passes + 1, "step {step}");
    }
    assert!(d.app.inner_y < top, "the page scrolled");
}
