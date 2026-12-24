//! The welcome tutorial and hint rules (G-76, P-onboarding): the same as Swift's `OnboardingRule`, shared by the Windows and
//! Android clients. Both sides pass `Tests/Fixtures/onboarding/cases.json`.

/// A hint shown once, the first time something happens. `name()` is what `ClientSettings::seen_hints` keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// Phone and tablet clients: the first window on the stage.
    StageFirstOpen,
    /// Mac and Windows: the first remote window.
    WindowFirstOpen,
    /// Phone and tablet clients: the first time the key palette shows.
    KeyPaletteFirstShow,
    /// Every client: the first time a connected server's screen lists its windows or apps (G-80).
    ServerFirstShow,
}

impl Hint {
    pub fn name(self) -> &'static str {
        match self {
            Self::StageFirstOpen => "stage.firstOpen",
            Self::WindowFirstOpen => "window.firstOpen",
            Self::KeyPaletteFirstShow => "keyPalette.firstShow",
            Self::ServerFirstShow => "server.firstShow",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::StageFirstOpen, Self::WindowFirstOpen, Self::KeyPaletteFirstShow, Self::ServerFirstShow].into_iter().find(|hint| hint.name() == name)
    }
}

/// What can show a hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    StageOpened,
    WindowOpened,
    KeyPaletteShown,
    ServerShown,
}

/// What opens by itself at launch, first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchSheet {
    Welcome,
    IdentifyKeyboard,
}

/// The launch argument UI tests pass so that the tutorial does not cover what they test (as on the Apple clients).
pub const SUPPRESS_ARGUMENT: &str = "-DMNoWelcome";

// parity: P-onboarding
/// Whether the welcome tutorial opens at launch.
pub fn shows_welcome(shows_welcome_on_launch: bool, is_suppressed: bool) -> bool {
    shows_welcome_on_launch && !is_suppressed
}

/// What opens first at launch: the tutorial before "Identify Keyboard", which is asked once the tutorial is closed.
pub fn first_launch_sheet(shows_welcome: bool, asks_which_keyboard: bool) -> Option<LaunchSheet> {
    if shows_welcome {
        Some(LaunchSheet::Welcome)
    } else if asks_which_keyboard {
        Some(LaunchSheet::IdentifyKeyboard)
    } else {
        None
    }
}

/// The hint `event` shows, if it has not been shown yet.
pub fn hint_for(event: Event, seen_hints: &[String]) -> Option<Hint> {
    let hint = match event {
        Event::StageOpened => Hint::StageFirstOpen,
        Event::WindowOpened => Hint::WindowFirstOpen,
        Event::KeyPaletteShown => Hint::KeyPaletteFirstShow,
        Event::ServerShown => Hint::ServerFirstShow,
    };
    (!seen_hints.iter().any(|name| name == hint.name())).then_some(hint)
}

/// `seen_hints` once `hint` was shown: added at the end, once. Names this build does not know stay.
pub fn marking(hint: Hint, seen_hints: &[String]) -> Vec<String> {
    let mut result = seen_hints.to_vec();
    if !result.iter().any(|name| name == hint.name()) {
        result.push(hint.name().to_string());
    }
    result
}

/// One page of the welcome tutorial: its heading and text (the Windows client's; the Apple clients' `WelcomeView` and Android's
/// `strings.xml` have the same sentences).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomePage {
    pub title: String,
    pub text: String,
}

/// The four pages of the Windows client's tutorial (W-101, wording G-80 / W-105): what DeskMelt does, the server, adding it,
/// opening windows. The Japanese is written as Japanese, not translated sentence by sentence (the Apple catalog's is the same).
pub fn welcome_pages(language: crate::overlay::Language) -> Vec<WelcomePage> {
    let page = |title: crate::localized::Text, text: crate::localized::Text| WelcomePage { title: title.get(language).to_string(), text: text.get(language).to_string() };
    vec![
        page(crate::localized::Text("Welcome to DeskMelt"),
             crate::localized::Text("The windows of another Mac or Windows PC appear here, and you use their apps as if they ran on this device.")),
        page(crate::localized::Text("Install DeskMelt Server"),
             crate::localized::Text("Install DeskMelt Server on the Mac or PC whose windows you want, and sign both devices in to the same Tailscale network (tailnet).")),
        page(crate::localized::Text("Add the Server"),
             crate::localized::Text("DeskMelt Server shows a pairing code in its menu bar menu (Mac) or its notification-area panel (Windows). Choose Add Server… here and enter the code. A server that is running on your tailnet is also listed in the sidebar, where you can select it.")),
        page(crate::localized::Text("Open Windows"),
             crate::localized::Text("Click a window in the server's list to open it here as a window of its own. Remote apps appear in the taskbar and Alt+Tab, one group per app. DeskMelt's commands are in the window's DeskMelt menu (Ctrl+Alt+Shift+D).")),
    ]
}

/// A hint's heading and text on the Windows client (the hints it shows: the first remote window and the server screen).
pub fn hint_text(hint: Hint, language: crate::overlay::Language) -> (String, String) {
    match hint {
        Hint::WindowFirstOpen => (
            crate::localized::text(language, "A Remote Window", &[]),
            crate::localized::text(language, "This is a window of the remote computer. DeskMelt's commands are in its DeskMelt menu (Ctrl+Alt+Shift+D), which also lists the shortcuts.", &[]),
        ),
        Hint::ServerFirstShow => (
            crate::localized::text(language, "The Server Screen", &[]),
            crate::localized::text(language, "Click a window to open it, or an app's icon to launch the app on the remote computer. Right-click a window or an icon for more, such as Close on Remote Machine and Quit.", &[]),
        ),
        Hint::StageFirstOpen => (crate::localized::text(language, "Using the Stage", &[]), String::new()),
        Hint::KeyPaletteFirstShow => (crate::localized::text(language, "The Key Palette", &[]), String::new()),
    }
}

/// The tallest the Windows client's shortcut sheet may be, in DIP (G-80: the height follows the rows up to this). Its rows
/// are `SHORTCUT_SHEET_ROW` high under a `SHORTCUT_SHEET_CHROME` of heading and buttons.
pub const SHORTCUT_SHEET_MAX_HEIGHT: i32 = 560;
pub const SHORTCUT_SHEET_ROW: i32 = 34;
pub const SHORTCUT_SHEET_CHROME: i32 = 84 + 20 + 34 + 20;

/// The Windows client's shortcut sheet: the DeskMelt menu's reserved shortcuts (`client_menu::Command::shortcut`, the same
/// list the menu shows) and the two that no menu item shows (`keys::ReservedShortcut`). `(keys, what they do)`.
pub fn shortcut_rows(language: crate::overlay::Language) -> Vec<(String, String)> {
    use crate::client_menu::{entries, Entry, WindowState};
    let mut rows: Vec<(String, String)> = entries(Some(WindowState { has_widgets: true, ..WindowState::default() }), &[], language)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item { title, command: Some(command), .. } => command.shortcut().map(|keys| (keys.to_string(), title)),
            _ => None,
        })
        .collect();
    rows.push(("Ctrl+Alt+Shift+I".into(), crate::localized::text(language, "Show or Hide Statistics", &[])));
    rows.push(("Ctrl+Alt+Shift+D".into(), crate::localized::text(language, "Open the DeskMelt Menu", &[])));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_string()).collect()
    }

    fn event(name: &str) -> Event {
        match name {
            "stageOpened" => Event::StageOpened,
            "windowOpened" => Event::WindowOpened,
            "keyPaletteShown" => Event::KeyPaletteShown,
            "serverShown" => Event::ServerShown,
            other => panic!("unknown event {other}"),
        }
    }

    #[test]
    fn the_cases_shared_with_swift_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/onboarding/cases.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        for item in fixture["welcome"].as_array().unwrap() {
            let shows = shows_welcome(item["showsWelcomeOnLaunch"].as_bool().unwrap(), item["isSuppressed"].as_bool().unwrap());
            assert_eq!(shows, item["shows"].as_bool().unwrap(), "{}", item["name"]);
        }
        for item in fixture["launchOrder"].as_array().unwrap() {
            let first = first_launch_sheet(item["showsWelcome"].as_bool().unwrap(), item["asksWhichKeyboard"].as_bool().unwrap());
            let expected = match item["first"].as_str() {
                Some("welcome") => Some(LaunchSheet::Welcome),
                Some("identifyKeyboard") => Some(LaunchSheet::IdentifyKeyboard),
                _ => None,
            };
            assert_eq!(first, expected, "{}", item["name"]);
        }
        for item in fixture["hints"].as_array().unwrap() {
            let hint = hint_for(event(item["event"].as_str().unwrap()), &strings(&item["seenHints"]));
            assert_eq!(hint.map(Hint::name), item["hint"].as_str(), "{}", item["name"]);
        }
        for item in fixture["marking"].as_array().unwrap() {
            let hint = Hint::from_name(item["hint"].as_str().unwrap()).unwrap();
            assert_eq!(marking(hint, &strings(&item["seenHints"])), strings(&item["result"]), "{}", item["name"]);
        }
    }

    #[test]
    fn the_shortcut_sheet_lists_every_reserved_shortcut_once() {
        for language in [crate::overlay::Language::English, crate::overlay::Language::Japanese] {
            let rows = shortcut_rows(language);
            let keys: Vec<_> = rows.iter().map(|(keys, _)| keys.as_str()).collect();
            for letter in ["W", "C", "S", "T", "J", "G", "I", "D"] {
                assert_eq!(keys.iter().filter(|key| **key == format!("Ctrl+Alt+Shift+{letter}")).count(), 1, "{letter}");
            }
            assert_eq!(welcome_pages(language).len(), 4);
            // The sheet fits its rows without scrolling (G-80).
            assert!(SHORTCUT_SHEET_CHROME + rows.len() as i32 * SHORTCUT_SHEET_ROW <= SHORTCUT_SHEET_MAX_HEIGHT);
        }
    }
}
