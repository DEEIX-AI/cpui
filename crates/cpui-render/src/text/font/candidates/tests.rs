//! Tests of the CJK language: the user's languages pick glyph forms, the app's takes precedence.

use super::*;

thread_local! {
    static LANGUAGE_LOOKUPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static LANGUAGES: std::cell::Cell<&'static [&'static str]> =
        const { std::cell::Cell::new(&["en-US", "ja-JP", "zh-CN"]) };
}

// Count creation of the iterator, including calls that never advance it.
pub(super) fn user_languages() -> impl Iterator<Item = String> {
    LANGUAGE_LOOKUPS.set(LANGUAGE_LOOKUPS.get() + 1);
    LANGUAGES.get().iter().copied().map(String::from)
}

#[cfg(any(windows, target_vendor = "apple", target_os = "android"))]
#[test]
fn an_explicit_cjk_language_never_asks_for_the_users_languages() {
    use crate::text::font::Fonts;
    use crate::{FontKind, FontSet};

    for language in ["ja", "ko", "zh-Hant", "zh-HK", "zh-CN", "fr"] {
        let set = FontSet {
            cjk_language: Some(language.into()),
            ..FontSet::default()
        };
        let mut fonts = Fonts::load(&set).unwrap();
        fonts.resolve(FontKind::Ui, false, '骨');
        assert_eq!(LANGUAGE_LOOKUPS.get(), 0, "{language}");
    }
}

/// A placeholder per weight would crowd configured fonts out of the 256 slots even when
/// the user's language needs no extra face.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn automatic_simplified_chinese_uses_no_extra_slots() {
    use crate::text::font::Fonts;
    use crate::{FontKind, FontSet, FontWeight};

    LANGUAGES.set(&["zh-CN"]);
    let mut set = FontSet::default();
    set.weights.mono = FontWeight(500);
    let mut automatic = Fonts::load(&set).unwrap();
    set.cjk_language = Some("zh-CN".into());
    let mut explicit = Fonts::load(&set).unwrap();
    assert_eq!(automatic.slots.len(), explicit.slots.len());
    for kind in [FontKind::Ui, FontKind::Mono] {
        assert_eq!(
            automatic.resolve(kind, false, '骨'),
            explicit.resolve(kind, false, '骨')
        );
        assert_eq!(automatic.slots.len(), explicit.slots.len());
    }
    assert_eq!(LANGUAGE_LOOKUPS.get(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn an_explicit_non_han_language_uses_simplified_forms() {
    use crate::text::font::{Fonts, Slot};
    use crate::{FontKind, FontSet};

    let file = |tag: &str| {
        let set = FontSet {
            cjk_language: Some(tag.into()),
            ..FontSet::default()
        };
        let mut fonts = Fonts::load(&set).unwrap();
        let (slot, glyph) = fonts.resolve(FontKind::Ui, false, '骨');
        assert_ne!(glyph, 0);
        let Slot::Ready(loaded) = &fonts.slots[usize::from(slot)] else {
            panic!("no face for Han");
        };
        loaded.origin.as_ref().unwrap().0.clone()
    };
    assert_eq!(file("fr"), file("zh-CN"));
    assert_ne!(file("fr"), file("ja"));
    assert_eq!(LANGUAGE_LOOKUPS.get(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn a_deferred_regional_face_can_take_the_last_slot() {
    use crate::text::font::{Fonts, Slot};
    use crate::{FontKind, FontSet};

    let mut fonts = Fonts::load(&FontSet::default()).unwrap();
    fonts.slots.resize_with(usize::from(u8::MAX), || Slot::Missing);
    for kind in [FontKind::Ui, FontKind::Mono] {
        let (slot, glyph) = fonts.resolve(kind, false, '骨');
        assert_eq!(slot, u8::MAX);
        assert_ne!(glyph, 0);
    }
    assert_eq!(LANGUAGE_LOOKUPS.get(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn only_the_first_han_fallback_asks_for_the_users_languages() {
    use crate::text::font::{Fonts, Slot};
    use crate::{FontKind, FontSet, FontSpec, FontStack, FontWeight};

    let mut set = FontSet::default();
    set.weights.mono = FontWeight(500);
    let listed = set.add(FontStack::proportional(vec![FontSpec::Path(
        "/System/Library/Fonts/Hiragino Sans GB.ttc".into(),
    )]));
    let mut fonts = Fonts::load(&set).unwrap();
    assert_eq!(LANGUAGE_LOOKUPS.get(), 0);
    for c in ['A', 'é', '😀', 'ب', 'א', '𝄞'] {
        assert_ne!(fonts.resolve(FontKind::Ui, false, c).1, 0, "{c}");
    }
    assert_eq!(fonts.resolve(listed, false, '骨').0, fonts.primary(listed));
    assert_eq!(LANGUAGE_LOOKUPS.get(), 0);

    for kind in [FontKind::Ui, FontKind::Mono] {
        let (slot, glyph) = fonts.resolve(kind, false, '骨');
        assert_ne!(glyph, 0);
        assert_eq!(LANGUAGE_LOOKUPS.get(), 1);
        let Slot::Ready(loaded) = &fonts.slots[usize::from(slot)] else {
            panic!("no face for Han");
        };
        let file = &loaded.origin.as_ref().unwrap().0;
        assert!(file.path.to_string_lossy().ends_with("W4.ttc"), "{file:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn shared_symbols_keep_the_regional_font_in_either_order() {
    use crate::{Font, FontSet, FontSystem};

    let width = |language: Option<&str>, text: &str| {
        let set = FontSet {
            cjk_language: language.map(String::from),
            ..FontSet::default()
        };
        let fonts = FontSystem::new(&set).unwrap();
        fonts.measure(Font::ui(16.0), text)
    };
    for text in ["骨∝", "∝骨", "骨∴", "≒骨", "骨⁇", "ℓ骨", "骨⬅", "⦿骨"] {
        assert_eq!(width(None, text), width(Some("ja"), text), "{text}");
    }
}

#[test]
fn chinese_japanese_and_korean_locales_pick_their_own_glyph_forms() {
    for (locale, language) in [
        ("zh_TW.UTF-8", "zh-tw"),
        ("zh_HK.UTF-8", "zh-hk"),
        ("zh_CN.UTF-8", "zh-cn"),
        ("ja_JP.UTF-8", "ja-jp"),
        ("ko_KR.UTF-8", "ko-kr"),
        ("zh", "zh-cn"),
        ("en_US.UTF-8", "zh-cn"),
        ("C", "zh-cn"),
        ("", "zh-cn"),
    ] {
        assert_eq!(cjk_language_of(locale), language, "{locale}");
    }
}

#[test]
fn the_app_language_overrides_the_system_language_for_cjk_glyphs() {
    assert_eq!(cjk_language(Some("zh-tw")), "zh-tw");
}

#[test]
fn han_forms_follow_the_first_language_written_with_han_characters() {
    for (tag, han) in [
        ("ja_JP.UTF-8", Some(Han::Japanese)),
        ("ko", Some(Han::Korean)),
        ("zh-CN", Some(Han::Simplified)),
        ("zh-Hans-HK", Some(Han::Simplified)),
        ("zh-TW", Some(Han::Traditional)),
        ("zh-Hant-CN", Some(Han::Traditional)),
        ("zh-Hant-HK", Some(Han::HongKong)),
        ("yue-MO", Some(Han::HongKong)),
        ("en-US", None),
    ] {
        assert_eq!(Han::of(tag), han, "{tag}");
    }
    let user = ["en-US", "ja-JP", "zh-CN"].map(String::from);
    assert_eq!(Han::preferred(user), Han::Japanese);
    assert_eq!(Han::preferred(["fr".into()]), Han::Simplified);
}

#[test]
fn every_platform_puts_the_japanese_font_ahead_and_keeps_emoji_in_place() {
    let first = |mut found: Candidates| match &mut found.han {
        Some(han) => han.files()[0].clone(),
        None => found.fallbacks[0].all().remove(0),
    };
    for (defaults, name) in [
        (
            windows::defaults as fn(Option<Han>) -> Candidates,
            "YuGothM.ttc",
        ),
        (apple::defaults, "W4.ttc"),
    ] {
        let plain = defaults(Some(Han::Simplified));
        let japanese = defaults(Some(Han::Japanese));
        let deferred = defaults(None);
        let emoji = |found: &Candidates| found.fallbacks[found.emoji].all();
        assert_eq!(emoji(&japanese), emoji(&plain), "{name}");
        assert_eq!(emoji(&deferred), emoji(&plain), "{name}");
        let expected = first(japanese);
        assert!(expected.path.to_string_lossy().ends_with(name));
        assert_eq!(first(deferred), expected, "{name}");
    }
    let android = first(android::defaults(Some(Han::Japanese)));
    assert_eq!(first(android::defaults(None)), android);
    assert_eq!(android.postscript.as_deref(), Some("NotoSansCJKjp-Regular"));
}
