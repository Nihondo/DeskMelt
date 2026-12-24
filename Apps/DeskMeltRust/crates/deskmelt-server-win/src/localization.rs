//! Embedded UI catalogs, selected by the user's UI languages (`dm_core::localization::choose`, as the client chooses).
//! Missing languages and keys fall back to English. The lookup is `dm_core::localization::Localizer`, shared with the
//! client's catalog (G-83 A1).

use dm_core::localization::Localizer;
use std::sync::OnceLock;

const CATALOGS: &[(&str, &str)] =
    &[("en", include_str!("../resources/locales/en.json")), ("ja", include_str!("../resources/locales/ja.json"))];

/// Renders a complete UI message. Named arguments allow translators to change word order.
pub fn text(key: &str, arguments: &[(&str, String)]) -> String {
    static LOCALIZER: OnceLock<Localizer> = OnceLock::new();
    LOCALIZER.get_or_init(|| Localizer::choosing(CATALOGS, &preferred_languages())).text(key, arguments)
}

#[cfg(windows)]
fn preferred_languages() -> Vec<String> {
    dm_win::locale::preferred_ui_languages()
}

#[cfg(not(windows))]
fn preferred_languages() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_fall_back_by_region_and_preference() {
        let args = &[("count", "2".into())];
        assert_eq!(Localizer::choosing(CATALOGS, &["ja-JP".into()]).text("tray_panel.connected", args), "2台が接続中");
        assert_eq!(Localizer::choosing(CATALOGS, &["fr".into(), "ja".into()]).text("tray.quit", &[]), "DeskMelt Serverを終了");
        assert_eq!(Localizer::choosing(CATALOGS, &["en-US".into(), "ja".into()]).text("tray.quit", &[]), "Quit DeskMelt Server");
        assert_eq!(Localizer::choosing(CATALOGS, &["fr".into()]).text("tray_panel.connected", args), "Connected: 2");
    }

    #[test]
    fn missing_keys_and_named_arguments_are_safe() {
        let localizer = Localizer::choosing(CATALOGS, &["ja".into()]);
        assert_eq!(localizer.text("future.key", &[]), "future.key");
        assert_eq!(
            localizer.text("tray_panel.connected", &[("count", "{count}".into())]),
            "{count}台が接続中"
        );
    }

    #[test]
    fn catalogs_have_the_same_keys_and_placeholders() {
        use dm_core::localization::{catalog_problems, parse_catalog};
        let english = parse_catalog(CATALOGS[0].1).unwrap();
        for (tag, json) in CATALOGS {
            let problems = catalog_problems(Some(&english), &parse_catalog(json).unwrap());
            assert!(problems.is_empty(), "{tag}: {problems:?}");
        }
    }
}
