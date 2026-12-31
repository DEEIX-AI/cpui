use super::*;

#[test]
fn text_after_a_key_waits_for_a_later_pass() {
    let mut input = Input::default();
    input.text.push('x');
    input.push_key(Key::Backspace);
    input.text.push('y');
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("x", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!((input.text.as_str(), input.keys.as_slice()), ("y", &[][..]));
}

#[test]
fn legacy_paste_ranges_follow_the_text_across_two_splits() {
    let mut input = Input::default();
    // Older hosts append clipboard text directly, without calling push_paste.
    input.push_key(Key::Backspace);
    input.push_shortcut(Shortcut::command('v'));
    input.text.push('猫');
    input.push_key(Key::Left);
    input.push_shortcut(Shortcut::command('v'));
    input.text.push('é');
    input.hold_later();
    assert!(input.widget_text().is_empty());
    assert!(!input.widget_pasted());
    for expected in ["猫", "é"] {
        input.end_frame();
        assert!(input.release_held());
        input.hold_later();
        assert_eq!(input.widget_text(), expected);
        assert_eq!(
            input.widget_pastes(),
            std::slice::from_ref(&(0..expected.len()))
        );
    }
}

#[test]
fn keys_after_tab_wait_and_keep_their_place() {
    let mut input = Input::default();
    input.keys.push(Key::Left);
    input.push_key(Key::Tab);
    input.push_key(Key::Backspace);
    input.text.push('z');
    input.hold_later();
    assert_eq!(input.keys, [Key::Left, Key::Tab]);
    input.end_frame();
    input.release_held();
    // Backspace still comes before `z`, so `z` waits once more.
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!(input.text, "z");
}

#[test]
fn a_typed_space_stays_with_its_text() {
    let mut input = Input::default();
    input.text.push('a');
    input.push_key(Key::Space);
    input.text.push_str(" b");
    input.hold_later();
    assert_eq!(input.text, "a b");
    assert_eq!(input.keys, [Key::Space]);
}

#[test]
fn text_after_a_space_still_follows_the_key_before_it() {
    let mut input = Input::default();
    input.push_key(Key::Backspace);
    input.push_key(Key::Space);
    input.text.push_str(" x");
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
}

#[test]
fn insert_and_delete_copy_paste_and_cut_outside_apple_platforms() {
    let with = |key, ctrl, shift| Shortcut {
        mods: Mods {
            ctrl,
            shift,
            ..Mods::default()
        },
        key: KeyCode::Named(key),
    };
    let (copy, paste, cut) = (
        with(Key::Insert, true, false),
        with(Key::Insert, false, true),
        with(Key::Delete, false, true),
    );
    let expected = match apple() {
        true => (Some(Key::Insert), false, Some(Key::Delete)),
        false => (Some(Key::Copy), true, Some(Key::Cut)),
    };
    assert_eq!((copy.editing(), paste.pastes(), cut.editing()), expected);
}
