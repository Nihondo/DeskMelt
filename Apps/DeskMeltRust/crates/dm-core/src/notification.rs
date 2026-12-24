//! The logic behind forwarding Windows toast notifications (protocol 18) that does not need Windows: which of the
//! notifications the system lists are new, how their text elements become a title and a body, and which windows
//! belong to the app that sent one.

use std::collections::HashSet;

/// Remembers the notifications already seen, so that each is sent once.
#[derive(Debug, Default)]
pub struct Seen {
    ids: HashSet<u32>,
    is_primed: bool,
}

impl Seen {
    /// The ids in `current` that were not in an earlier call. The first call only learns what is already there (the
    /// notifications in the action center when watching began are not news), and ids that left the list are forgotten.
    pub fn fresh(&mut self, current: &[u32]) -> Vec<u32> {
        let now: HashSet<u32> = current.iter().copied().collect();
        let fresh = if self.is_primed {
            current.iter().copied().filter(|id| !self.ids.contains(id)).collect()
        } else {
            Vec::new()
        };
        self.ids = now;
        self.is_primed = true;
        fresh
    }

    /// Watching stopped: the next call starts over.
    pub fn reset(&mut self) {
        self.ids.clear();
        self.is_primed = false;
    }
}

// parity: P-own-app
/// Whether an app ID belongs to DeskMelt itself: a toast's AUMID or a Mac bundle ID (`DeskMelt.Client`,
/// `com.dmng.deskmelt.*`), or the executable path an unpackaged Windows app is known by (`deskmelt.exe`,
/// `deskmelt-server.exe`, `deskmelt-mcp.exe`, or legacy `deskmelt-client.exe`). The
/// client shows each forwarded notification as a toast of `DeskMelt.Client`; if the server on the same PC forwarded that
/// toast again, the two would pass it back and forth for ever, and a client's own window offered by the server on its
/// PC would capture itself. `OwnApp.isOwn` (DMProtocol) is the same rule; both pass
/// `Packages/DeskMeltKit/Tests/Fixtures/server/own-app.json`.
pub fn is_own_app(app_id: &str) -> bool {
    let id = app_id.trim().to_ascii_lowercase();
    if id.starts_with("deskmelt.") || id.starts_with("com.dmng.deskmelt.") {
        return true;
    }
    let file = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    file == "deskmelt.exe" || (file.starts_with("deskmelt-") && file.ends_with(".exe"))
}

/// The first text element is the title and the others the body, one per line. A toast with one element has only a body.
pub fn split_text(elements: &[String]) -> (String, String) {
    let elements: Vec<&str> = elements.iter().map(|text| text.trim()).filter(|text| !text.is_empty()).collect();
    match elements.as_slice() {
        [] => (String::new(), String::new()),
        [only] => (String::new(), (*only).into()),
        [title, rest @ ..] => ((*title).into(), rest.join("\n")),
    }
}

/// A window the server offers, as far as matching needs it.
#[derive(Clone, Copy, Debug)]
pub struct AppWindow<'a> {
    pub window_id: u32,
    /// `WindowInfo.bundle_id`: the AUMID of a packaged app, else the lower-case executable path.
    pub app_id: &'a str,
    pub app_name: &'a str,
}

/// The windows of the app a notification came from, in the order given (front first). A toast names its app by AUMID
/// and a display name. An AUMID equals the window's app ID for packaged apps; a desktop app's AUMID can be a path
/// (`{known folder}\\sub\\tool.exe`, which `resolved_path` is the lower-case result of) that equals the window's app ID;
/// otherwise the executable is found by the AUMID's last part, and the display name is the last resort.
pub fn windows_of_app(aumid: &str, resolved_path: Option<&str>, display_name: &str, windows: &[AppWindow]) -> Vec<u32> {
    let by_id = |window: &&AppWindow| {
        !aumid.is_empty()
            && (window.app_id.eq_ignore_ascii_case(aumid) || resolved_path.is_some_and(|path| window.app_id.eq_ignore_ascii_case(path)))
    };
    let stems = aumid_stems(aumid);
    let by_executable = |window: &&AppWindow| {
        executable_stem(window.app_id).is_some_and(|name| stems.iter().any(|stem| name.eq_ignore_ascii_case(stem)))
    };
    let by_name = |window: &&AppWindow| {
        !display_name.trim().is_empty() && window.app_name.trim().eq_ignore_ascii_case(display_name.trim())
    };
    for matches in [&by_id as &dyn Fn(&&AppWindow) -> bool, &by_executable, &by_name] {
        let found: Vec<u32> = windows.iter().filter(|window| matches(window)).map(|window| window.window_id).collect();
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Names an executable could go by in an AUMID: the file name of a path, or the last part of `Vendor.Tool`.
fn aumid_stems(aumid: &str) -> Vec<&str> {
    let mut stems = Vec::new();
    if let Some(file) = aumid.rsplit('\\').next().filter(|_| aumid.contains('\\')) {
        stems.push(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file));
    }
    if let Some(last) = aumid.rsplit(['.', '!']).next().filter(|_| !aumid.contains('\\')) {
        stems.push(last);
    }
    stems.retain(|stem| !stem.is_empty());
    stems
}

/// `c:\program files\tool\tool.exe` → `tool`; None for an AUMID.
fn executable_stem(app_id: &str) -> Option<&str> {
    let file = app_id.rsplit(['\\', '/']).next()?;
    let stem = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE"))?;
    (!stem.is_empty()).then_some(stem)
}

/// Whether a toast on screen is the one the server sent: the text blocks it shows (title first, then the body lines)
/// against the text elements of the notification. The toast may show fewer lines than were sent, and a line it cuts
/// short ends with an ellipsis; any other difference (`Build` against `Build complete`) is another notification.
pub fn toast_matches(shown: &[String], sent: &[String]) -> bool {
    let clean = |texts: &[String]| -> Vec<String> {
        texts.iter().map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|text| !text.is_empty()).collect()
    };
    let (shown, sent) = (clean(shown), clean(sent));
    !shown.is_empty() && shown.len() <= sent.len() && shown.iter().zip(&sent).all(|(shown, sent)| same_line(shown, sent))
}

/// Whether the visible text identifies exactly the requested current notification, even when a toast hides lines.
pub fn toast_has_unique_id(shown: &[String], id: u32, notifications: &[(u32, Vec<String>)]) -> bool {
    let mut matches = notifications.iter().filter(|(_, texts)| toast_matches(shown, texts));
    matches.next().is_some_and(|(matched, _)| *matched == id) && matches.next().is_none()
}

fn same_line(shown: &str, sent: &str) -> bool {
    if shown == sent {
        return true;
    }
    let cut = shown.strip_suffix('\u{2026}').or_else(|| shown.strip_suffix("...")).map(str::trim_end);
    cut.is_some_and(|cut| !cut.is_empty() && sent.starts_with(cut))
}

/// The window a pressed notification opened, from the windows of its app before the press and a moment later (`front`
/// is the one in front, if any): a new window first, else a different window brought to the front. None when nothing
/// has changed yet. An existing window that stays as it was is not an answer, since the app may still be opening
/// another one.
pub fn opened_window(before: &[u32], before_front: Option<u32>, now: &[u32], now_front: Option<u32>) -> Option<u32> {
    if let Some(front) = now_front.filter(|front| !before.contains(front)) {
        return Some(front);
    }
    if let Some(new) = now.iter().copied().find(|id| !before.contains(id)) {
        return Some(new);
    }
    now_front.filter(|front| Some(*front) != before_front)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).into()).collect()
    }

    #[test]
    fn deskmelts_own_toasts_are_recognized() {
        assert!(is_own_app("DeskMelt.Client"));
        assert!(is_own_app("deskmelt.client"));
        assert!(is_own_app("com.dmng.deskmelt.DeskMeltClient"));
        assert!(!is_own_app("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"));
        assert!(!is_own_app("DeskMeltFan.App"));
        assert!(!is_own_app(""));
    }

    #[test]
    fn own_apps_match_the_shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/own-app.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 15);
        for case in cases {
            let id = case["appID"].as_str().unwrap();
            assert_eq!(is_own_app(id), case["expected"].as_bool().unwrap(), "{id:?}");
        }
    }

    #[test]
    fn the_first_call_only_learns_what_is_there() {
        let mut seen = Seen::default();
        assert!(seen.fresh(&[1, 2]).is_empty());
        assert_eq!(seen.fresh(&[1, 2, 3]), vec![3]);
        assert!(seen.fresh(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn dismissed_notifications_are_forgotten_and_a_reset_starts_over() {
        let mut seen = Seen::default();
        seen.fresh(&[1]);
        assert!(seen.fresh(&[]).is_empty());
        assert_eq!(seen.fresh(&[1]), vec![1], "an id that came back is news");
        seen.reset();
        assert!(seen.fresh(&[1, 5]).is_empty());
    }

    #[test]
    fn text_elements_become_title_and_body() {
        assert_eq!(split_text(&text(&["Alice", "Lunch?", "At noon"])), ("Alice".into(), "Lunch?\nAt noon".into()));
        assert_eq!(split_text(&text(&["Build finished"])), (String::new(), "Build finished".into()));
        assert_eq!(split_text(&text(&["  ", "Title ", "Body"])), ("Title".into(), "Body".into()));
        assert_eq!(split_text(&[]), (String::new(), String::new()));
    }

    #[test]
    fn windows_are_found_by_aumid_then_executable_then_name() {
        let windows = [
            AppWindow { window_id: 1, app_id: "c:\\apps\\chat\\chat.exe", app_name: "Chat" },
            AppWindow { window_id: 2, app_id: "microsoft.windowsnotepad_8wekyb3d8bbwe!app", app_name: "Notepad" },
            AppWindow { window_id: 3, app_id: "c:\\tools\\other.exe", app_name: "Other" },
            AppWindow { window_id: 4, app_id: "microsoft.windowsnotepad_8wekyb3d8bbwe!app", app_name: "Notepad" },
        ];
        let find = |aumid, path, name| windows_of_app(aumid, path, name, &windows);
        assert_eq!(find("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", None, "Notepad"), vec![2, 4]);
        assert_eq!(find("Vendor.Chat", None, "Whatever"), vec![1]);
        assert_eq!(find("{GUID}\\Unknown", None, "other"), vec![3]);
        assert_eq!(find("{F38BF404}\\apps\\chat\\chat.exe", Some("c:\\apps\\chat\\chat.exe"), ""), vec![1]);
        assert_eq!(find("{F38BF404}\\tools\\other.exe", None, ""), vec![3], "the file name of a path AUMID");
        assert!(find("Nothing", None, "Nobody").is_empty());
        assert!(find("", None, "").is_empty());
    }

    #[test]
    fn a_toast_is_matched_by_all_its_lines() {
        let sent = text(&["Build", "Finished in 3 s", "main"]);
        assert!(toast_matches(&text(&["Build", "Finished in 3 s"]), &sent), "the toast may show fewer lines");
        assert!(toast_matches(&text(&[" Build ", "Finished  in 3 s", "main"]), &sent));
        assert!(toast_matches(&text(&["Bui\u{2026}"]), &sent), "a cut line ends with an ellipsis");
        assert!(!toast_matches(&text(&["Build"]), &text(&["Build complete"])), "a prefix alone is another notification");
        assert!(!toast_matches(&text(&["Build", "Failed"]), &sent), "same title, other body");
        assert!(!toast_matches(&text(&["Build complete"]), &text(&["Build"])), "the toast cannot say more than was sent");
        assert!(!toast_matches(&[], &sent));
        assert!(!toast_matches(&text(&["\u{2026}"]), &sent));
    }

    #[test]
    fn a_visible_toast_must_uniquely_identify_the_requested_notification() {
        let first = (1, text(&["Build", "Passed"]));
        let identical = (2, text(&["Build", "Passed"]));
        let different = (3, text(&["Build", "Failed"]));
        let full = text(&["Build", "Passed"]);
        assert!(!toast_has_unique_id(&full, 1, std::slice::from_ref(&identical)), "a removed ID must not press a later toast");
        assert!(toast_has_unique_id(&full, 1, std::slice::from_ref(&first)));
        assert!(!toast_has_unique_id(&full, 1, &[first.clone(), identical]));
        assert!(toast_has_unique_id(&full, 1, &[first.clone(), different.clone()]));
        assert!(!toast_has_unique_id(&text(&["Build"]), 1, &[first.clone(), different]));
        assert!(!toast_has_unique_id(&text(&["Bui…"]), 1, &[first, (4, text(&["Building", "Other"]))]));
        assert!(!toast_has_unique_id(&[], 1, &[]));
    }

    #[test]
    fn the_opened_window_is_a_new_or_newly_fronted_one() {
        assert_eq!(opened_window(&[1, 2], Some(1), &[1, 2], Some(1)), None, "nothing changed yet");
        assert_eq!(opened_window(&[1, 2], Some(1), &[1, 2, 3], Some(1)), Some(3), "a new window");
        assert_eq!(opened_window(&[1, 2], Some(1), &[1, 2, 3], Some(3)), Some(3));
        assert_eq!(opened_window(&[1, 2], Some(1), &[1, 2], Some(2)), Some(2), "another window came to the front");
        assert_eq!(opened_window(&[], None, &[4], Some(4)), Some(4), "the app started");
        assert_eq!(opened_window(&[1], None, &[1], None), None, "no window in front before or after");
    }
}
