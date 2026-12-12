//! Avatars: the name for assistive technology, sizes, and groups that overlap and count.

use crate::common::{sized, window};
use cpui::accesskit::Role;
use cpui::{App, Bitmap, Color, Gradient, Ui};
use cpui_test::Harness;

#[test]
fn an_avatar_is_named_and_as_large_as_asked() {
    struct Portraits(Bitmap);
    impl App for Portraits {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.avatar("Ada Lovelace").image(&self.0);
            ui.avatar("Solo").large();
        }
    }

    let photo = Bitmap::from_rgba(8, 4, vec![200_u8; 8 * 4 * 4]).unwrap();
    let harness = window(Portraits(photo));
    assert_eq!(harness.get(Role::Image, "Ada Lovelace").rect().w, 32.0);
    assert_eq!(harness.get(Role::Image, "Solo").rect().w, 40.0);
}

#[test]
fn fallback_colors_paint_inside_the_circle_and_do_not_tint_the_photo() {
    const BASE: u32 = 0x0000ff;
    const SHADE: u32 = 0xff0000;
    const INK: u32 = 0x00ff00;
    struct Styled(Option<Bitmap>);
    impl App for Styled {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let shade = Color::hex(SHADE);
            let fade = Gradient::linear(90.0, shade, shade.alpha(0.0)).from_at(0.25).to_at(0.75);
            let avatar = ui
                .avatar("Ada Lovelace")
                .size(64)
                .bg(Color::hex(BASE))
                .bg_gradient(fade)
                .text_color(Color::hex(INK));
            if let Some(photo) = &self.0 {
                avatar.image(photo);
            }
        }
    }

    let mut harness = sized(Styled(None), 80.0, 80.0);
    let pixel = |harness: &Harness<Styled>, x, y| {
        let image = harness.snapshot();
        image.pixels[(y * image.width + x) as usize] & 0xff_ffff
    };
    let window_color = pixel(&harness, 79, 79);
    assert_eq!(pixel(&harness, 0, 0), window_color, "outside the disc");
    assert_eq!(pixel(&harness, 8, 32), SHADE, "opaque end of the gradient");
    assert_eq!(pixel(&harness, 55, 32), BASE, "transparent gradient");
    let drawn = harness.snapshot().pixels.iter().any(|p| p & 0xff_ffff == INK);
    assert!(drawn, "initials use the text color");

    // The outer columns are cropped; the middle is half clear and half yellow.
    let edge = [255, 0, 255, 255];
    let photo = [edge, [0; 4], [255, 255, 0, 255], edge].as_flattened().repeat(2);
    harness.app.0 = Some(Bitmap::from_rgba(4, 2, photo).unwrap());
    harness.frame();
    assert_eq!(pixel(&harness, 8, 32), window_color, "clear photo");
    assert_eq!(pixel(&harness, 55, 32), 0xffff00, "opaque photo");
}

#[test]
fn a_group_overlaps_and_counts_what_it_does_not_show() {
    #[derive(Default)]
    struct Team {
        limited: bool,
    }
    impl App for Team {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let group = ui.avatar_group();
            let group = if self.limited { group.max(3) } else { group };
            group.children(|ui| {
                for name in ["One A", "Two B", "Three C", "Four D", "Five E"] {
                    ui.avatar(name).size(16);
                }
            });
        }
    }

    let mut harness = window(Team::default());
    let images = harness.all(Role::Image);
    assert_eq!(images.len(), 5);
    let (first, second) = (images[0].rect(), images[1].rect());
    // Each 16-pixel disc has a 2-pixel ring and overlaps by a quarter of 16.
    assert_eq!(first.w, 20.0);
    assert_eq!(second.x - first.x, 16.0);

    harness.app.limited = true;
    harness.frame();
    let images = harness.all(Role::Image);
    let names: Vec<_> = images.iter().map(|image| image.name().unwrap_or_default()).collect();
    assert_eq!(names, ["One A", "Two B", "Three C"]);
    harness.get(Role::Label, "+2");
}

#[test]
fn names_show_initials_or_the_given_name() {
    const NAMES: [(&str, &str); 8] = [
        ("张伟", "张伟"),
        ("王小明", "小明"),
        ("欧阳娜娜", "娜娜"),
        ("伟", "伟"),
        ("김민수", "민수"),
        ("grace hopper", "GH"),
        ("Ada", "A"),
        ("山田 太郎", "山太"),
    ];
    struct Names;
    impl App for Names {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            for (name, _) in NAMES {
                ui.avatar(name).size(48);
            }
        }
    }

    let harness = window(Names);
    let labels = harness.all(Role::Label);
    let shown: Vec<_> = labels.iter().map(|label| label.name().unwrap_or_default()).collect();
    assert_eq!(shown, NAMES.map(|(_, initials)| initials));
}
