use crate::app::App;
use crate::context::{Context, ImeKind};
use crate::input::Key;
use crate::offscreen::Offscreen;
use crate::theme::Theme;
use crate::ui::Ui;

#[derive(Default)]
struct Fields {
    name: String,
    secret: String,
    notes: String,
    focus: usize,
}

impl App for Fields {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().w_fill().gap(18).children(|ui| {
            let name = ui.text_input(&mut self.name).response();
            let secret = ui.text_input(&mut self.secret).password().response();
            let notes = ui.textarea(&mut self.notes).multiline(4).response();
            ui.focus(&[name, secret, notes][self.focus]);
        });
    }
}

#[test]
fn ime_follows_the_focused_field_while_input_stays_active() {
    let mut target = Offscreen::new(360.0, 320.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Fields::default();
    for (focus, kind) in [
        (0, ImeKind::Text),
        (1, ImeKind::Password),
        (2, ImeKind::Multiline),
    ] {
        app.focus = focus;
        assert!(ctx.frame(&mut target, &mut app).ime);
        assert_eq!(ctx.ime.unwrap().kind, kind);
    }
    ctx.input.push_key(Key::Enter);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.notes, "\n");
    app.focus = 0;
    ctx.frame(&mut target, &mut app);
    assert_eq!(ctx.ime.unwrap().kind, ImeKind::Text);
}

#[test]
fn a_focused_field_can_change_keyboard_without_changing_id() {
    struct Field {
        value: String,
        password: bool,
    }

    impl App for Field {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let input = ui.textarea(&mut self.value).multiline(1).autofocus();
            if self.password {
                input.password();
            }
        }
    }

    let mut target = Offscreen::new(360.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Field {
        value: String::new(),
        password: false,
    };
    ctx.frame(&mut target, &mut app);
    let first = ctx.ime.unwrap();
    assert_eq!(first.kind, ImeKind::Multiline);
    app.password = true;
    ctx.frame(&mut target, &mut app);
    let second = ctx.ime.unwrap();
    assert_eq!(second.id, first.id);
    assert_eq!(second.kind, ImeKind::Password);
}
