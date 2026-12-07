//! Multi-layer `Shadow` on `Style` and `Container`: rendering, rounded clip, partial damage and
//! hover transitions.

use cpui::{App, Color, Context, Offscreen, Rect, Shadow, Style, Theme, Ui};

struct CardPage {
    shadows: Vec<Shadow>,
    overflow_hidden: bool,
    hover_extra: Option<Shadow>,
    rect: Rect,
}

impl App for CardPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(60)).children(|ui| {
            let mut card = ui
                .column()
                .w(120)
                .h(60)
                .bg(Color::hex(0xffffff))
                .rounded(12)
                .shadows(self.shadows.iter().copied());
            if self.overflow_hidden {
                card = card.overflow_hidden();
            }
            if let Some(extra) = self.hover_extra {
                card = card.hover(|s| s.add_shadow(extra.blur, extra.offset, extra.color));
            }
            let (_, resp) = card.children_with_response(|ui| {
                if self.overflow_hidden {
                    ui.container(Style::column().fill().bg(Color::hex(0xffffff)));
                }
            });
            self.rect = resp.rect();
        });
    }
}

fn pixel(snap: &cpui::Snapshot, x: u32, y: u32) -> (u8, u8, u8) {
    let px = snap.pixels[(y * snap.width + x) as usize];
    (
        ((px >> 16) & 0xff) as u8,
        ((px >> 8) & 0xff) as u8,
        (px & 0xff) as u8,
    )
}

#[test]
fn stacked_shadows_paint_outer_layer_and_trigger_partial_damage() {
    let mut target = Offscreen::new(260.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = CardPage {
        shadows: vec![Shadow::new(2, 1, Color::hex(0x000000).alpha(0.5))],
        overflow_hidden: false,
        hover_extra: None,
        rect: Rect::default(),
    };
    ctx.frame(&mut target, &mut app);
    let settled = ctx.frame(&mut target, &mut app);
    assert_eq!(settled.damaged, 0.0);

    // Sample 10px below the card's bottom center: outside the 2px+1px first shadow, inside a
    // wider 24px+10px colored ambient shadow.
    let sx = (app.rect.x + app.rect.w / 2.0) as u32;
    let sy = (app.rect.bottom() + 10.0) as u32;
    let before = pixel(target.snapshot(), sx, sy);

    // Add a wide blue ambient shadow layer: partial damage must repaint the expanded outset.
    app.shadows.push(Shadow::new(24, 10, Color::hex(0x0000ff).alpha(0.8)));
    let out = ctx.frame(&mut target, &mut app);
    assert!(out.drawn && out.damaged > 0.0);
    let after = pixel(target.snapshot(), sx, sy);
    assert!(
        i32::from(after.2) > i32::from(after.0) + 10 && after != before,
        "expected outer pixel to pick up blue ambient shadow layer: before={before:?}, after={after:?}"
    );

    // Steady frame with two shadow layers incurs zero damage.
    assert_eq!(ctx.frame(&mut target, &mut app).damaged, 0.0);

    // Removing the second shadow layer clears the outer blue pixels cleanly via partial damage.
    app.shadows.pop();
    let cleared = ctx.frame(&mut target, &mut app);
    assert!(cleared.drawn && cleared.damaged > 0.0);
    assert_eq!(
        pixel(target.snapshot(), sx, sy),
        before,
        "outer shadow pixels must clear completely when second layer is removed"
    );
}

#[test]
fn rounded_clip_container_renders_multiple_shadow_layers() {
    let mut target = Offscreen::new(260.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = CardPage {
        shadows: vec![
            Shadow::new(2, 1, Color::hex(0x000000).alpha(0.1)),
            Shadow::new(24, 10, Color::hex(0xff0000).alpha(0.8)),
        ],
        overflow_hidden: true,
        hover_extra: None,
        rect: Rect::default(),
    };
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);

    // Inside the node's clip rect, the bottom-left rounded corner cutout reveals the outer
    // shadow layers drawn by `paint_rounded_clip`.
    let sx = (app.rect.x + 1.0) as u32;
    let sy = (app.rect.bottom() - 1.0) as u32;
    let px = pixel(target.snapshot(), sx, sy);
    assert!(
        i32::from(px.0) > i32::from(px.2) + 10,
        "expected red second shadow layer in rounded-clip corner cutout: {px:?}"
    );
}

#[test]
fn hover_adds_and_blends_extra_shadow_layer() {
    let mut target = Offscreen::new(260.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut app = CardPage {
        shadows: vec![Shadow::new(2, 1, Color::hex(0x000000).alpha(0.2))],
        overflow_hidden: false,
        hover_extra: Some(Shadow::new(24, 10, Color::hex(0x00aa00).alpha(0.85))),
        rect: Rect::default(),
    };
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);

    let sx = (app.rect.x + app.rect.w / 2.0) as u32;
    let sy = (app.rect.bottom() + 10.0) as u32;
    let idle = pixel(target.snapshot(), sx, sy);

    // Move pointer onto the card to activate the hover state's added shadow layer.
    ctx.input.pointer = Some((app.rect.x + app.rect.w / 2.0, app.rect.y + app.rect.h / 2.0));
    ctx.frame(&mut target, &mut app);
    let hovered = pixel(target.snapshot(), sx, sy);
    assert!(
        i32::from(hovered.1) > i32::from(hovered.0) + 10 && hovered != idle,
        "expected hover extra green shadow layer: idle={idle:?}, hovered={hovered:?}"
    );
}
