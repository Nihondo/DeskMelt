//! Finding one step of a remote menu path on the server (`MenuPathMatcher` in DMProtocol does the same for the Mac
//! server). Both pass the cases of `Packages/DeskMeltKit/Tests/Fixtures/server/menu-path.json`.

// parity: P-menu-path
/// The position, among `items` (each its own index and title, in order), of the item the step names. An item whose
/// index and title both match wins; if the menu changed, only a title that no sibling shares is safe: a changed menu
/// must never press an unrelated or ambiguous command.
pub fn position<'a>(items: impl IntoIterator<Item = (i64, &'a str)> + Clone, index: i64, title: &str) -> Option<usize> {
    if let Some(found) = items.clone().into_iter().position(|(own, name)| own == index && name == title) {
        return Some(found);
    }
    let mut matches = items.into_iter().enumerate().filter(|(_, (_, name))| *name == title);
    let (found, _) = matches.next()?;
    matches.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/menu-path.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let items: Vec<(i64, String)> = case["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| (pair[0].as_i64().unwrap(), pair[1].as_str().unwrap().to_owned()))
                .collect();
            let step = &case["step"];
            let found = position(
                items.iter().map(|(index, title)| (*index, title.as_str())),
                step[0].as_i64().unwrap(),
                step[1].as_str().unwrap(),
            );
            assert_eq!(found, case["expected"].as_u64().map(|n| n as usize), "{}", case["name"]);
        }
    }
}
