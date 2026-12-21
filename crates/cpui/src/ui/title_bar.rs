//! Built-in OS window controls overlay for [`Options::integrated_title_bar`] on Windows and
//! Linux. On macOS, `NSWindow` draws the native traffic lights so `title_bar_layout` is empty.
//!
//! On Linux, buttons are rendered by the host's `libgtk-3.so.0` + `libcairo.so.2` using the active
//! GTK theme and icon theme (`window-minimize-symbolic`, `window-maximize-symbolic`,
//! `window-restore-symbolic`, `window-close-symbolic`). On Windows, buttons are rendered using the
//! system's `Segoe Fluent Icons` / `Segoe MDL2 Assets` font with Win11 Snap Layouts (`HTMAXBUTTON`).

use cpui_render::Color;

use crate::layout::{Place, Side};
use crate::platform;
use crate::style::Style;
use crate::ui::Kind;
use crate::window::{NativeCaptionSprites, TitleBarButton, TitleBarLayout};

use super::Ui;

/// Fallback Windows 11 close hover fill (`#C42B1C`).
const WIN_CLOSE_HOVER: Color = Color::hex(0xC42B1C);
/// Fallback Linux close hover fill (`#E01B24`).
const LINUX_CLOSE_HOVER: Color = Color::hex(0xE01B24);

impl<'a> Ui<'a> {
    /// Draws the OS-managed window control buttons for an integrated title bar on Windows and
    /// Linux, keeping them above the app's title bar content and registering each button as a
    /// title-bar widget (and the maximize button for Windows 11 Snap Layouts).
    pub(crate) fn integrated_title_bar_controls(&mut self) {
        let mut layout = self.ctx.title_bar_layout.clone();
        if layout.is_empty() {
            return;
        }
        if self.ctx.title_bar_bar_height > layout.height {
            layout.height = self.ctx.title_bar_bar_height.min(64.0);
        }
        let dark = self.ctx.theme.is_dark();
        let sprites = platform::native_caption_sprites(dark, self.ctx.scale, &layout);
        if !layout.left.is_empty() {
            self.render_caption_group(&layout, sprites.as_ref(), &layout.left, Side::Left, "left");
        }
        if !layout.right.is_empty() {
            self.render_caption_group(
                &layout,
                sprites.as_ref(),
                &layout.right,
                Side::Right,
                "right",
            );
        }
    }

    fn render_caption_group(
        &mut self,
        layout: &TitleBarLayout,
        sprites: Option<&NativeCaptionSprites>,
        buttons: &[TitleBarButton],
        side: Side,
        side_key: &'static str,
    ) {
        let group_w = buttons.len() as f32 * layout.button_width + layout.margin_x * 2.0;
        let bar_h = layout.height;
        let style = Style::row()
            .w(group_w)
            .h(bar_h)
            .pl(layout.margin_x)
            .pr(layout.margin_x)
            .items_center();

        // `Place::Edge` positions the group flush at y = 0 and the window's left/right edge
        // without the floating-popup `FLOAT_GAP` clamp, preserving vertical alignment and
        // Windows Fitts's Law corner-close hit targets.
        self.float_layer(Place::Edge(side), style, false, |ui| {
            let group_id = ui.next_id(Kind::Container).with(side_key);
            ui.nested(group_id, |ui| {
                for &btn in buttons {
                    ui.render_caption_button(layout, sprites, btn);
                }
            });
        });
    }

    fn render_caption_button(
        &mut self,
        layout: &TitleBarLayout,
        sprites: Option<&NativeCaptionSprites>,
        kind: TitleBarButton,
    ) {
        let maximized = self.window_maximized();
        let btn_w = layout.button_width;
        let btn_h = if layout.windows_style {
            layout.height
        } else {
            (layout.height - 12.0).max(26.0)
        };

        let (_, resp) = if let Some(native) = sprites {
            let states = native.for_button(kind, maximized);
            let slot_style = Style::row().w(btn_w).h(btn_h).items_center().justify_center();
            self.container(slot_style).children_with_response(|ui| {
                let is_active = ui.ctx.active == Some(ui.parent);
                let is_hovered = ui.ctx.hovered() == Some(ui.parent);
                let bmp = if is_active {
                    &states.active
                } else if is_hovered {
                    &states.hover
                } else {
                    &states.normal
                };
                ui.image(bmp).size(btn_w, btn_h);
            })
        } else {
            let radius = if layout.windows_style { 0.0 } else { 6.0 };
            let theme = self.ctx.theme;
            let dark = theme.is_dark();
            let hover_bg = match kind {
                TitleBarButton::Close if layout.windows_style => WIN_CLOSE_HOVER,
                TitleBarButton::Close => LINUX_CLOSE_HOVER,
                _ if dark => Color::hex(0xFFFFFF).alpha(0.09),
                _ => Color::hex(0x000000).alpha(0.06),
            };
            let normal_fg = theme.foreground;
            let close_hover_fg = Color::hex(0xFFFFFF);
            let win_style = layout.windows_style;
            let slot_style =
                Style::row().w(btn_w).h(btn_h).rounded(radius).items_center().justify_center();
            self.container(slot_style)
                .hover(move |s| s.bg(hover_bg))
                .children_with_response(|ui| {
                    let is_hovered = ui.ctx.hovered() == Some(ui.parent);
                    let fg = if kind == TitleBarButton::Close && is_hovered {
                        close_hover_fg
                    } else {
                        normal_fg
                    };
                    render_fallback_glyph(ui, kind, maximized, win_style, fg);
                })
        };

        // Register in `title_bar_widgets` so edge-resizing never intercepts corner clicks.
        self.ctx.title_bar_widgets.insert(resp.id);
        if kind == TitleBarButton::Maximize {
            self.ctx.maximize_button = Some(resp.id);
        }

        if resp.clicked() {
            match kind {
                TitleBarButton::Minimize => self.minimize_window(),
                TitleBarButton::Maximize => self.set_window_maximized(!maximized),
                TitleBarButton::Close => self.request_close(),
            }
        }
    }
}

fn render_fallback_glyph(
    ui: &mut Ui<'_>,
    kind: TitleBarButton,
    maximized: bool,
    windows_style: bool,
    fg: Color,
) {
    match kind {
        TitleBarButton::Minimize => {
            ui.canvas(14, 14).pointer_events_none().paint(|p| {
                p.line((2.0, 7.0), (12.0, 7.0), 1.15, fg);
            });
        }
        TitleBarButton::Maximize if !maximized => {
            let corner = if windows_style { 0.5 } else { 2.0 };
            ui.container(Style::row().w(10).h(10).rounded(corner).border(1, fg))
                .children(|_| {});
        }
        TitleBarButton::Maximize => {
            ui.canvas(14, 14).pointer_events_none().paint(|p| {
                let w = 1.1;
                p.line((4.5, 2.5), (11.5, 2.5), w, fg);
                p.line((11.5, 2.5), (11.5, 9.5), w, fg);
                p.line((2.5, 4.5), (9.5, 4.5), w, fg);
                p.line((9.5, 4.5), (9.5, 11.5), w, fg);
                p.line((9.5, 11.5), (2.5, 11.5), w, fg);
                p.line((2.5, 11.5), (2.5, 4.5), w, fg);
            });
        }
        TitleBarButton::Close => {
            ui.canvas(14, 14).pointer_events_none().paint(|p| {
                p.line((2.5, 2.5), (11.5, 11.5), 1.15, fg);
                p.line((11.5, 2.5), (2.5, 11.5), 1.15, fg);
            });
        }
    }
}
