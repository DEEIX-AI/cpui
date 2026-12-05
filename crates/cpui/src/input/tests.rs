use super::*;

#[test]
fn text_after_a_key_waits_for_a_later_pass() {
    let mut input = Input::default();
    input.text.push('x');
    input.push_key(Key::Backspace);
    input.text.push('y');
    assert!(input.hold_later());
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("x", &[Key::Backspace][..])
    );
    input.end_frame();
    assert!(input.release_held());
    assert_eq!((input.text.as_str(), input.keys.as_slice()), ("y", &[][..]));
    assert!(!input.hold_later());
}

#[test]
fn keys_after_tab_wait_and_keep_their_place() {
    let mut input = Input::default();
    input.keys.push(Key::Left);
    input.push_key(Key::Tab);
    input.push_key(Key::Backspace);
    input.text.push('z');
    assert!(input.hold_later());
    assert_eq!(input.keys, [Key::Left, Key::Tab]);
    input.end_frame();
    assert!(input.release_held());
    // Backspace still comes before `z`, so `z` waits once more.
    assert!(input.hold_later());
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
    input.end_frame();
    assert!(input.release_held());
    assert_eq!(input.text, "z");
}

#[test]
fn a_typed_space_stays_with_its_text() {
    let mut input = Input::default();
    input.text.push('a');
    input.push_key(Key::Space);
    input.text.push_str(" b");
    assert!(!input.hold_later());
    assert_eq!(input.text, "a b");
}

#[test]
fn text_after_a_space_still_follows_the_key_before_it() {
    let mut input = Input::default();
    input.push_key(Key::Backspace);
    input.push_key(Key::Space);
    input.text.push_str(" x");
    assert!(input.hold_later());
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

#[test]
fn undo_and_redo_are_editing_keys() {
    assert_eq!(Shortcut::command('z').editing(), Some(Key::Undo));
    assert_eq!(Shortcut::command('z').shift().editing(), Some(Key::Redo));
    // Control + Y redoes outside Apple platforms; Command + Y does not.
    let redo_y = match apple() {
        true => None,
        false => Some(Key::Redo),
    };
    assert_eq!(Shortcut::command('y').editing(), redo_y);
    // A bare z still types.
    assert_eq!(Shortcut::new('z').editing(), None);
    // Focused text inputs claim them, so an app's own bindings do not also fire.
    assert!(KeySet::EDITING.contains(Key::Undo));
    assert!(KeySet::EDITING.contains(Key::Redo));
}
