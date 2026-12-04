//! Tests of platform fallback candidates and CJK language selection.

use super::*;

#[test]
fn windows_has_a_separate_hangul_fallback_and_keeps_its_emoji_index() {
    use crate::text::font_path::windows_fonts;

    let defaults = windows::defaults();
    let dir = windows_fonts();
    let korean = FontFile::first(dir.join("malgun.ttf"));
    let mut korean_slots = defaults.fallbacks.iter().filter(|slot| slot.files.contains(&korean));
    let slot = korean_slots.next().expect("a fallback slot for Malgun Gothic");
    assert_eq!(slot.files.as_slice(), std::slice::from_ref(&korean));
    assert!(korean_slots.next().is_none());
    assert_eq!(defaults.emoji, 3);
    assert_eq!(
        defaults.fallbacks[defaults.emoji].files,
        [FontFile::first(dir.join("seguiemj.ttf"))]
    );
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
    // Without one it follows the system language.
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default();
    assert_eq!(cjk_language(None), cjk_language_of(&locale));
}
