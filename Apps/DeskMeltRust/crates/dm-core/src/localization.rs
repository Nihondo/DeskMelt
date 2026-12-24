//! Choosing the language of the Windows apps' text, filling in a sentence's named arguments, and looking sentences up in
//! JSON catalogs: the same for the server's catalogs (`deskmelt-server-win/src/localization.rs`, keys such as
//! `tray.quit`) and the client's (`dm_client_core::localized`, the English sentence is the key as in Apple's
//! `DMLocalization`) (G-83 A1, 2026-12-07).

use std::collections::BTreeMap;

/// One language's sentences: key → sentence with `{name}` arguments.
pub type Catalog = BTreeMap<String, String>;

/// Reads a catalog (a JSON object of strings).
pub fn parse_catalog(json: &str) -> Result<Catalog, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

/// Looks a key up in the chosen language, then in the fallback language, then gives the key itself.
pub struct Localizer {
    fallback: Catalog,
    translated: Catalog,
}

impl Localizer {
    pub fn new(fallback: Catalog, translated: Catalog) -> Self {
        Self { fallback, translated }
    }

    /// Of `catalogs` (language tag, JSON), the one `languages` choose (`choose`); the first catalog is the fallback and
    /// the choice when none is supported. Panics on a catalog that is not valid JSON (they are compiled in).
    pub fn choosing(catalogs: &[(&str, &str)], languages: &[String]) -> Self {
        let tags: Vec<&str> = catalogs.iter().map(|(tag, _)| *tag).collect();
        let chosen = choose(languages, &tags).unwrap_or(0);
        let read = |index: usize| parse_catalog(catalogs[index].1).unwrap_or_else(|error| panic!("catalog {}: {error}", catalogs[index].0));
        Self::new(read(0), read(chosen))
    }

    /// The sentence of `key` as it is (arguments not filled), or `None` when no catalog has it.
    pub fn template(&self, key: &str) -> Option<&str> {
        self.translated.get(key).or_else(|| self.fallback.get(key)).map(String::as_str)
    }

    /// The sentence of `key` with its arguments filled; the key itself when no catalog has it.
    pub fn text(&self, key: &str, arguments: &[(&str, String)]) -> String {
        fill(self.template(key).unwrap_or(key), arguments)
    }

    #[cfg(test)]
    fn forget(&mut self, key: &str) {
        self.translated.remove(key);
    }
}

/// The names of `{name}` arguments in `sentence`, sorted.
pub fn placeholders(sentence: &str) -> Vec<&str> {
    let mut names: Vec<_> = sentence.split('{').skip(1).filter_map(|part| part.split_once('}').map(|(name, _)| name)).collect();
    names.sort();
    names
}

/// What is wrong with `catalog` against `reference` (the fallback language, or for a catalog whose keys are the English
/// sentences, `None`: then each key is its own reference): a key only one of them has, an empty sentence, or a sentence
/// whose arguments differ. Empty when nothing is.
pub fn catalog_problems(reference: Option<&Catalog>, catalog: &Catalog) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(reference) = reference {
        problems.extend(reference.keys().filter(|key| !catalog.contains_key(*key)).map(|key| format!("missing: {key}")));
        problems.extend(catalog.keys().filter(|key| !reference.contains_key(*key)).map(|key| format!("left over: {key}")));
    }
    for (key, sentence) in catalog {
        if sentence.is_empty() {
            problems.push(format!("empty: {key}"));
        }
        let expected = reference.and_then(|reference| reference.get(key)).map_or(key.as_str(), String::as_str);
        if placeholders(expected) != placeholders(sentence) {
            problems.push(format!("arguments differ: {key}"));
        }
    }
    problems
}

/// Which of `supported` (language tags such as `en`, `ja`) the user's UI languages, most preferred first, choose: the first
/// one that is supported exactly (`ja-jp`) or by its language (`ja-JP` → `ja`). `None` when none is.
pub fn choose(languages: &[String], supported: &[&str]) -> Option<usize> {
    languages.iter().find_map(|language| {
        let normalized = language.to_ascii_lowercase().replace('_', "-");
        let base = normalized.split('-').next().unwrap_or("");
        supported.iter().position(|tag| *tag == normalized).or_else(|| supported.iter().position(|tag| *tag == base))
    })
}

/// `template` with each `{name}` replaced by its argument. The template is read once, so an argument that holds braces is
/// never taken for another placeholder; a placeholder without an argument stays as it is.
pub fn fill(template: &str, arguments: &[(&str, String)]) -> String {
    let mut result = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}').map(|offset| start + offset) else {
            rest = &rest[start..];
            break;
        };
        let name = &rest[start + 1..end];
        result.push_str(arguments.iter().find(|(key, _)| *key == name).map_or(&rest[start..=end], |(_, value)| value));
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn the_first_supported_language_by_region_or_language() {
        let supported = ["en", "ja"];
        assert_eq!(choose(&tags(&["ja-JP"]), &supported), Some(1));
        assert_eq!(choose(&tags(&["fr-FR", "ja-JP"]), &supported), Some(1));
        assert_eq!(choose(&tags(&["en-US", "ja"]), &supported), Some(0));
        assert_eq!(choose(&tags(&["ja_JP"]), &supported), Some(1));
        assert_eq!(choose(&tags(&["fr"]), &supported), None);
        assert_eq!(choose(&[], &supported), None);
    }

    fn catalog(pairs: &[(&str, &str)]) -> Catalog {
        pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
    }

    #[test]
    fn the_chosen_catalog_then_the_fallback_then_the_key() {
        let catalogs = [("en", r#"{"quit": "Quit", "count": "{count} connected"}"#), ("ja", r#"{"quit": "終了", "count": "{count}台"}"#)];
        let mut japanese = Localizer::choosing(&catalogs, &tags(&["ja-JP"]));
        assert_eq!(japanese.text("count", &[("count", "2".into())]), "2台");
        japanese.forget("quit");
        assert_eq!(japanese.text("quit", &[]), "Quit");
        assert_eq!(japanese.text("future", &[]), "future");
        assert_eq!(japanese.template("future"), None);
        assert_eq!(Localizer::choosing(&catalogs, &tags(&["fr"])).text("quit", &[]), "Quit");
    }

    #[test]
    fn catalog_problems_name_keys_arguments_and_empty_sentences() {
        let english = catalog(&[("a", "A {x}"), ("b", "B")]);
        assert!(catalog_problems(Some(&english), &catalog(&[("a", "エー{x}"), ("b", "ビー")])).is_empty());
        let problems = catalog_problems(Some(&english), &catalog(&[("a", "エー{y}"), ("c", "")]));
        assert_eq!(problems, ["missing: b", "left over: c", "arguments differ: a", "empty: c"]);
        // English sentences as keys: each key is its own reference.
        assert!(catalog_problems(None, &catalog(&[("Open {name}", "{name}を開く")])).is_empty());
        assert_eq!(catalog_problems(None, &catalog(&[("Open {name}", "開く")])), ["arguments differ: Open {name}"]);
    }

    #[test]
    fn named_arguments_are_filled_once() {
        assert_eq!(fill("{count} connected", &[("count", "2".into())]), "2 connected");
        assert_eq!(fill("{a} {b}", &[("a", "{b}".into()), ("b", "x".into())]), "{b} x");
        assert_eq!(fill("{missing} and {", &[]), "{missing} and {");
    }
}
