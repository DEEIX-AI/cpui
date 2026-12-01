//! Integrated title-bar insets, draggable title bars and double-click maximize.

use std::time::{Duration, Instant};

use cpui::{App, Context, Offscreen, Rect, Theme, TitleBarInsets, Ui};

#[derive(Default)]
struct Chrome {
    insets: TitleBarInsets,
    bar: Rect,
    button: Rect,
    button_clicks: u32,
    disabled: bool,
}

impl App for Chrome {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.insets = ui.title_bar_insets();
        let (_, bar) = ui
            .row()
            .w_fill()
            .h(self.insets.height.max(36.0))
            .pl(self.insets.left)
            .pr(self.insets.right)
            .disabled(self.disabled)
            .drag_window()
            .children_with_response(|ui| {
                let btn = ui.button("Sidebar").ghost().response();
                self.button = btn.rect();
                if btn.clicked() {
                    self.button_clicks += 1;
                }
            });
        self.bar = bar.rect();
    }
}

fn setup(insets: TitleBarInsets) -> (Offscreen, Context, Chrome) {
    let mut target = Offscreen::new(400.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.set_title_bar_insets(insets);
    let mut app = Chrome::default();
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    (target, ctx, app)
}

#[test]
fn title_bar_insets_reach_ui_and_pad_children() {
    let insets = TitleBarInsets::new(78.0, 12.0, 32.0);
    let (_, _, app) = setup(insets);
    assert_eq!(app.insets, insets);
    assert!(
        app.button.x >= 78.0,
        "button clears left traffic lights: {:?}",
        app.button
    );
}

#[test]
fn dragging_empty_title_bar_space_drags_window_while_buttons_stay_clickable() {
    let (mut target, mut ctx, mut app) = setup(TitleBarInsets::new(78.0, 0.0, 36.0));
    let empty = (app.bar.right() - 20.0, app.bar.y + app.bar.h / 2.0);
    let btn = (
        app.button.x + app.button.w / 2.0,
        app.button.y + app.button.h / 2.0,
    );

    // Dragging on empty space requests a window drag once the pointer moves.
    ctx.input.pointer = Some(empty);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let out = ctx.frame(&mut target, &mut app);
    assert!(!out.drag_window, "press alone does not drag");

    ctx.input.pointer = Some((empty.0 + 4.0, empty.1));
    let out = ctx.frame(&mut target, &mut app);
    assert!(out.drag_window, "moving while held drags the window");

    // Next frame clears the one-shot request.
    (ctx.input.released, ctx.input.down) = (true, false);
    let out = ctx.frame(&mut target, &mut app);
    assert!(!out.drag_window);

    // Pressing and dragging on the button inside the title bar does not drag the window.
    ctx.input.pointer = Some(btn);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut target, &mut app);
    ctx.input.pointer = Some((btn.0 + 2.0, btn.1));
    let out = ctx.frame(&mut target, &mut app);
    assert!(!out.drag_window, "child widget handles its own pointer");
    (ctx.input.released, ctx.input.down) = (true, false);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.button_clicks, 1);
}

#[test]
fn double_clicking_empty_title_bar_toggles_maximize() {
    let (mut target, mut ctx, mut app) = setup(TitleBarInsets::new(78.0, 0.0, 36.0));
    let empty = (app.bar.right() - 20.0, app.bar.y + app.bar.h / 2.0);
    let btn = (
        app.button.x + app.button.w / 2.0,
        app.button.y + app.button.h / 2.0,
    );
    let start = Instant::now();
    let double_click =
        |ctx: &mut Context, target: &mut Offscreen, app: &mut Chrome, at: (f32, f32), base: u64| {
            let mut out = ctx.frame(target, app);
            for step in 0..2u64 {
                ctx.input.time = Some(start + Duration::from_millis(base + step * 100));
                ctx.input.pointer = Some(at);
                (ctx.input.pressed, ctx.input.down) = (true, true);
                ctx.frame(target, app);
                ctx.input.time = Some(start + Duration::from_millis(base + step * 100 + 20));
                ctx.input.pointer = Some(at);
                (ctx.input.released, ctx.input.down) = (true, false);
                out = ctx.frame(target, app);
            }
            out
        };

    let out = double_click(&mut ctx, &mut target, &mut app, empty, 0);
    assert!(out.toggle_maximize, "double click toggles maximize");
    assert!(
        !ctx.frame(&mut target, &mut app).toggle_maximize,
        "one-shot request clears"
    );

    // Double-clicking a button inside the title bar does not maximize the window.
    let out = double_click(&mut ctx, &mut target, &mut app, btn, 1_000);
    assert!(!out.toggle_maximize);

    // Disabled drag bar does not maximize.
    app.disabled = true;
    let out = double_click(&mut ctx, &mut target, &mut app, empty, 2_000);
    assert!(!out.toggle_maximize);
}
