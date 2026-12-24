//! The client's sentences in the user's language (G-83 A, 2026-12-07). As in Apple's `DMLocalization`, the English
//! sentence is the key and the English text; `resources/locales/ja.json` gives the Japanese sentence of each key. A
//! sentence takes named `{arguments}`, so a translation can put them in another order. The lookup is
//! `dm_core::localization::Localizer`, shared with the Windows server's catalogs.
//!
//! A key missing from the Japanese catalog shows in English (as Apple's does); the tests below fail when a sentence the
//! sources look up (`localized::tr(…, "…")`, `localized::text(…, "…", …)`, `Text("…")`) is not a key, or when a translation's
//! arguments differ from its key's. `scripts/check-android-strings.py` compares the catalog with Apple's.

use crate::overlay::Language;
use dm_core::localization::{Catalog, Localizer, fill, parse_catalog};
use std::sync::OnceLock;

const JAPANESE: &str = include_str!("../resources/locales/ja.json");

fn japanese() -> &'static Localizer {
    static LOCALIZER: OnceLock<Localizer> = OnceLock::new();
    LOCALIZER.get_or_init(|| Localizer::new(Catalog::new(), parse_catalog(JAPANESE).expect("valid Japanese catalog")))
}

/// A fixed sentence of the UI, kept as its English text (the catalog key) until it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Text(pub &'static str);

impl Text {
    /// The sentence in `language`.
    pub fn get(self, language: Language) -> &'static str {
        tr(language, self.0)
    }

    /// Whether the Japanese catalog has this sentence (otherwise it shows in English).
    pub fn is_translated(self) -> bool {
        japanese().template(self.0).is_some_and(|sentence| !sentence.is_empty())
    }

    /// The English sentence (the key).
    pub const fn english(self) -> &'static str {
        self.0
    }
}

/// The fixed sentence `english` in `language`.
pub fn tr(language: Language, english: &'static str) -> &'static str {
    match language {
        Language::English => english,
        Language::Japanese => japanese().template(english).unwrap_or(english),
    }
}

/// The sentence `english` in `language`, with its `{name}` arguments filled.
pub fn text(language: Language, english: &str, arguments: &[(&str, String)]) -> String {
    match language {
        Language::English => fill(english, arguments),
        Language::Japanese => japanese().text(english, arguments),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_core::localization::catalog_problems;
    use std::path::Path;

    #[test]
    fn the_catalog_is_valid_and_each_translation_has_its_keys_arguments() {
        let catalog = parse_catalog(JAPANESE).unwrap();
        let problems = catalog_problems(None, &catalog);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn sentences_are_looked_up_with_their_arguments() {
        let english = text(Language::English, "{file} was not found next to DeskMelt.", &[("file", "x.exe".into())]);
        assert_eq!(english, "x.exe was not found next to DeskMelt.");
        let japanese = text(Language::Japanese, "{file} was not found next to DeskMelt.", &[("file", "x.exe".into())]);
        assert_eq!(japanese, "DeskMelt と同じ場所に x.exe が見つかりません。");
        assert_eq!(tr(Language::Japanese, "A sentence nobody translated"), "A sentence nobody translated");
    }

    /// The string literal after the first argument of each `localized::<function>(` call in `source`, or for
    /// `function` `Text`, the literal of each `Text("…")`.
    fn looked_up(source: &str, function: &str) -> Vec<String> {
        let call = if function == "Text" { "Text(".to_string() } else { format!("localized::{function}(") };
        let mut keys = Vec::new();
        let mut rest = source;
        while let Some(start) = rest.find(&call) {
            // `Text(` alone: not `MyText(` nor an enum's `PadBinding::Text(`.
            let is_whole_word = function != "Text" || !rest[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':');
            rest = &rest[start + call.len()..];
            if !is_whole_word {
                continue;
            }
            let after = if function == "Text" {
                rest
            } else {
                let Some(comma) = rest.find(',') else { break };
                rest[comma + 1..].trim_start()
            };
            let Some(body) = after.strip_prefix('"') else { continue };
            let mut key = String::new();
            let mut chars = body.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => match chars.next() {
                        Some('n') => key.push('\n'),
                        Some(other) => key.push(other),
                        None => break,
                    },
                    '"' => break,
                    _ => key.push(c),
                }
            }
            keys.push(key);
        }
        keys
    }

    #[test]
    fn the_scan_finds_literal_sentences_across_lines() {
        let source = "localized::tr(language, \"Open\") + crate::localized::text(\n    language,\n    \"Say \\\"{x}\\\"\",\n    &[])";
        assert_eq!(looked_up(source, "tr"), ["Open"]);
        assert_eq!(looked_up(source, "text"), ["Say \"{x}\""]);
        assert_eq!(looked_up("const A: Text = Text(\"Open\"); let b = MyText(\"no\"); PadBinding::Text(\"x\")", "Text"), ["Open"]);
    }

    fn rust_files(folder: &Path, files: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, files);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }

    #[test]
    fn every_sentence_the_sources_look_up_is_a_key() {
        let catalog = parse_catalog(JAPANESE).unwrap();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut files = Vec::new();
        for name in ["dm-client-core/src", "deskmelt-client-win/src", "dm-android/src"] {
            rust_files(&crates.join(name), &mut files);
        }
        let mut missing = Vec::new();
        for path in files.iter().filter(|path| !path.ends_with("localized.rs")) {
            let source = std::fs::read_to_string(path).unwrap();
            let keys = ["tr", "text", "Text"].into_iter().flat_map(|function| looked_up(&source, function));
            for key in keys {
                if !catalog.contains_key(&key) {
                    missing.push(format!("{}: {key}", path.display()));
                }
            }
        }
        assert!(missing.is_empty(), "not in resources/locales/ja.json: {missing:#?}");
    }
}
