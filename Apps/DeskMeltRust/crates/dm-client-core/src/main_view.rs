//! What the client's main screen says and offers, without the window (`DMClientUI/MainView.swift`,
//! `ServerDetailView.swift`, `AddServerView.swift`, `UnlockView.swift`): the words of its states, its banners, its
//! buttons and its context menus in English and Japanese, and the layout rules that are not drawing. The Mac client's
//! sentences and translations are used wherever the thing is the same, so that the two screens read alike; the
//! Windows client draws them (`deskmelt-client-win`'s `main_window`).

use dm_protocol::{EncodingProfile, LaunchableApp, Scale, ServerPlatform, VideoCodec, WindowInfo};

use crate::connection::State;
use crate::overlay::Language;
use crate::settings_form::Text;

/// `text` in `language`.
pub fn pick(language: Language, text: Text) -> &'static str {
    text.get(language)
}

/// Why the remote computer takes no input right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKind {
    /// Its screen is locked: input reaches the lock screen.
    ScreenLocked,
    /// Another user is on its display.
    OtherUser,
}

// MARK: Words

pub const SERVERS: Text = Text("Servers");
pub const APPS: Text = Text("Apps");
pub const REFRESH: Text = Text("Refresh");
pub const DISCONNECT: Text = Text("Disconnect");
pub const CONNECT: Text = Text("Connect");
pub const CONNECT_TIP: Text = Text("Connects with the saved pairing code");
pub const ADD_SERVER: Text = Text("Add Server");
pub const ADD_SERVER_ELLIPSIS: Text = Text("Add Server…");
pub const NO_SERVER_SELECTED: Text = Text("No Server Selected");
pub const NO_SERVER_HINT: Text = Text("Add a Mac or Windows PC running DeskMelt Server, or pick one in the sidebar.");
pub const NO_WINDOWS: Text = Text("No Windows");
/// Shown until the server's list of windows has come (an empty list that has not come is not "no windows").
pub const LOADING_WINDOWS: Text = Text("Loading Windows…");
pub const NO_WINDOWS_HINT: Text = Text("Launch an app above or on the remote machine, then refresh.");
pub const SEARCH_PROMPT: Text = Text("Search Apps and Windows");
pub const NO_SEARCH_RESULTS: Text = Text("No Results");
/// The title of the search that found nothing, with what was searched for (`ContentUnavailableView.search(text:)`).
pub fn no_search_results(language: Language, query: &str) -> String {
    crate::localized::text(language, "No Results for “{query}”", &[("query", query.to_string())])
}
pub const NO_SEARCH_RESULTS_HINT: Text = Text("Try a different app name or window title.");
/// The sidebar's toggle (the system's own words on a Mac, where it is a toolbar item of `NavigationSplitView`).
/// The tooltip of the × in the search field.
pub const CLEAR_SEARCH: Text = Text("Clear");
pub const HIDE_SIDEBAR: Text = Text("Hide Sidebar");
pub const SHOW_SIDEBAR: Text = Text("Show Sidebar");
pub const MINIMIZED: Text =Text("Minimized");
pub const OPEN_BADGE: Text = Text("Open");
pub const STOP_VIEWING: Text = Text("Stop Viewing");
pub const DISMISS: Text = Text("Dismiss");
/// The button that dismisses a window's status message (W-45, "This window runs as administrator…").
pub const OK: Text = Text("OK");
pub const UNLOCK_BUTTON: Text = Text("Unlock…");
/// The button of the message that a system dialog is open on the remote Mac (M-21).
pub const OPEN_ENTIRE_SCREEN: Text = Text("Open Entire Screen");
/// The buttons of the message that asks to control administrator windows and prompts (W-136).
pub const ALLOW: Text = Text("Allow");
pub const NOT_NOW: Text = Text("Not Now");
pub const SETTINGS: Text = Text("Settings…");
pub const TAILNET: Text = Text("Tailnet");
pub const LOOK_FOR_PEERS: Text = Text("Look for Macs and Windows PCs on your tailnet");
pub const ON_TAILNET: Text = Text("On your tailnet");
pub const CHOOSE_PEER: Text = Text("Choose a device…");
pub const CONNECT_ELLIPSIS: Text = Text("Connect…");
pub const PEER_AVAILABLE_HINT: Text = Text("DeskMelt Server is running on this machine. Connect with its pairing code, shown in the DeskMelt Server menu.");
pub const PEER_UNAVAILABLE_HINT: Text = Text("DeskMelt Server does not answer on this machine.");

/// The tailnet provider's human-facing state; raw CLI output and account/device metadata are never error text.
pub fn discovery_message(error: crate::peer_discovery::DiscoveryError) -> Text {
    use crate::peer_discovery::DiscoveryError;
    match error {
        DiscoveryError::NotInstalled => Text("Tailscale is not installed."),
        DiscoveryError::NotRunning => Text("Tailscale is not running."),
        DiscoveryError::UnexpectedOutput => Text("Could not read the Tailscale device list."),
        DiscoveryError::TimedOut => Text("Tailscale did not respond in time. Try refreshing."),
        DiscoveryError::Empty => Text("No other Macs or Windows PCs on your tailnet."),
    }
}

/// The sidebar's status tooltip, matching the Mac client's PeerRow.
pub fn peer_tooltip(language: Language, peer: &crate::peer_discovery::Peer) -> String {
    use crate::peer_discovery::ServerState;
    let state = match peer.state {
        ServerState::Available => Text("DeskMelt Server is running"),
        ServerState::Checking => Text("checking…"),
        ServerState::Unavailable => Text("DeskMelt Server is not running"),
        ServerState::Offline => Text("offline"),
    };
    format!("{} — {}", peer.host, pick(language, state))
}

// The Add Server window.
pub const HOST: Text = Text("Host");
pub const HOST_PROMPT: Text = Text("Tailscale host name or IP");
pub const PORT: Text = Text("Port");
pub const PAIRING_CODE: Text = Text("Pairing Code");
pub const CODE_PROMPT: Text = Text("XXXX-XXXX-XXXX-XXXX");
pub const CODE_SAVED: Text = Text("Saved");
pub const CANCEL: Text = Text("Cancel");
pub const ADD_SERVER_HINT: Text =
    Text("Open “Pair with Code” in DeskMelt Server on the remote machine and enter the six digits, or copy its pairing code.");
/// The six boxes of the code "Pair with Code" shows (G-94), and the switch to the sixteen-character pairing code.
pub const CODE: Text = Text("Code");
pub const SIX_DIGIT_CODE: Text = Text("Six-digit code");
pub const USE_PAIRING_CODE: Text = Text("Enter the Pairing Code (16 Characters)");
pub const USE_SIX_DIGIT_CODE: Text = Text("Enter the Six-Digit Code");
pub const SAVED_CODE_NOTE: Text = Text("Leave it empty to use the saved pairing code.");
/// How many boxes the code has.
pub const SIX_DIGITS: usize = 6;

/// The digits of what was typed or pasted into the six boxes, full-width ones too, at most six (`OneTimeCodeField.digits`).
pub fn six_digits(text: &str) -> String {
    text.chars()
        .filter_map(|character| match character {
            '0'..='9' => Some(character),
            '\u{FF10}'..='\u{FF19}' => char::from_u32(character as u32 - 0xFF10 + u32::from(b'0')),
            _ => None,
        })
        .take(SIX_DIGITS)
        .collect()
}
pub const PAIRING_LINK_HINT: Text = Text("A pairing link (deskmelt://pair?…) pasted into Host fills in all three.");

// The server's desktop widgets (G-102 / W-127): the main window's row, the panel and the picker.
pub const WIDGETS: Text = Text("Widgets");
pub const WIDGETS_NONE_CHOSEN: Text = Text("None chosen");
pub const WIDGETS_NOT_LISTED: Text = Text("Not listed yet");
/// The server's list came, without any of the chosen widgets (agy R24).
pub const WIDGETS_NOT_ON_SERVER: Text = Text("Not on the server now");
pub const WIDGETS_CHOOSE: Text = Text("Choose…");
pub const WIDGETS_LOADING: Text = Text("Loading Widgets…");
pub const WIDGETS_NONE_ON_SERVER: Text = Text("None of the chosen widgets is on the server now.");
pub const WIDGETS_SOME_MISSING: Text = Text("Some chosen widgets are not on the server now.");
pub const WIDGETS_FORGET_MISSING: Text = Text("Forget Them");
pub const WIDGETS_SERVER_HAS_NONE: Text = Text("The server has no widgets on its desktop.");
pub const WIDGETS_CHOOSE_BELOW: Text = Text("Choose widgets from the list below.");
pub const WIDGETS_MOVE_UP: Text = Text("Move Up");
pub const WIDGETS_MOVE_DOWN: Text = Text("Move Down");
pub const WIDGETS_DONE: Text = Text("Done");

// The Unlock window.
pub const PASSWORD: Text = Text("Password");
pub const UNLOCK: Text = Text("Unlock");
pub const UNLOCK_NOTE: Text = Text("Your login password for the remote machine is typed into its lock screen. It is not saved.");

/// "Unlock {name}".
pub fn unlock_title(language: Language, name: &str) -> String {
    crate::localized::text(language, "Unlock {name}", &[("name", name.to_string())])
}

/// The tooltip of an app tile.
pub fn launch_tip(language: Language, app: &str) -> String {
    crate::localized::text(language, "Launch {app} on the remote machine", &[("app", app.to_string())])
}

/// The tooltip of a window card: "app — title", or the app alone.
pub fn window_tip(app: &str, title: &str) -> String {
    if title.is_empty() { app.to_string() } else { format!("{app} — {title}") }
}

// MARK: Search

/// The main list's search, kept locally across server changes. Like `ServerDetailView`, it trims surrounding
/// whitespace and matches app display names or window app names/titles, ignoring case. Filtering keeps the caller's
/// order (including displays) and leaves its catalogs untouched. Locale-specific collation is not applied here.
#[derive(Default)]
pub struct CatalogSearch {
    query: String,
    /// What was typed, trimmed, for showing it back ("No Results for “…”").
    text: String,
}

impl CatalogSearch {
    /// Prepare a query from the native search field's text; an empty query restores the whole list.
    pub fn new(text: &str) -> Self {
        Self { query: text.trim().to_lowercase(), text: text.trim().to_string() }
    }

    /// The query as typed (trimmed).
    pub fn text(&self) -> &str {
        &self.text
    }

    fn matches(&self, text: &str) -> bool {
        self.query.is_empty() || text.to_lowercase().contains(&self.query)
    }

    /// App tiles whose display names contain the query, in their existing order.
    pub fn apps<'a>(&self, apps: &'a [LaunchableApp]) -> Vec<&'a LaunchableApp> {
        apps.iter().filter(|app| self.matches(&app.name)).collect()
    }

    /// Window cards whose app names or titles contain the query, in their existing order.
    pub fn windows<'a>(&self, windows: &'a [WindowInfo]) -> Vec<&'a WindowInfo> {
        windows.iter().filter(|window| self.matches(&window.app_name) || self.matches(&window.title)).collect()
    }
}

// MARK: State

/// The server's state as the small capsule in its header says it (`StatePill`): a locked screen is told here, not by
/// the connection.
pub fn pill(state: &State, lock: Option<LockKind>) -> Text {
    match state {
        State::Connected if lock == Some(LockKind::ScreenLocked) => Text("Locked"),
        State::Connected => Text("Connected"),
        State::Connecting => Text("Connecting"),
        State::Reconnecting { .. } => Text("Reconnecting"),
        State::Failed(_) => Text("Failed"),
        State::Closed => Text("Not Connected"),
    }
}

/// What the body says while the connection is being made or made again (with a spinner); nothing otherwise.
pub fn busy_text(state: &State, language: Language) -> Option<String> {
    match state {
        State::Connecting => Some(pick(language, Text("Connecting…")).to_string()),
        State::Reconnecting { attempt } => Some(crate::localized::text(language, "Reconnecting (attempt {attempt})…", &[("attempt", attempt.to_string())])),
        _ => None,
    }
}

/// Whether there is a connection to cancel (`Disconnect`) rather than one to make (`Connect`): a failed connection is over,
/// and the way on is to try again.
pub fn is_live(state: &State) -> bool {
    matches!(state, State::Connecting | State::Connected | State::Reconnecting { .. })
}

/// The reason to show in the header's error strip: the connection's own error, else why it failed.
pub fn error_text<'a>(error: Option<&'a str>, state: &'a State) -> Option<&'a str> {
    error.or(match state {
        State::Failed(reason) => Some(reason.as_str()),
        _ => None,
    })
}

/// The banner of a locked or inactive remote session (`LockBanner`): its headline and its detail. `can_unlock` is whether
/// the server can type the password into its lock screen.
pub fn lock_text(lock: LockKind, platform: Option<ServerPlatform>, can_unlock: bool, language: Language) -> (String, String) {
    let name = match platform.unwrap_or(ServerPlatform::MacOs) {
        ServerPlatform::MacOs => "Mac",
        ServerPlatform::Windows => "Windows PC",
    };
    let headline = match lock {
        LockKind::ScreenLocked => crate::localized::text(language, "The remote {name} is locked", &[("name", name.to_string())]),
        LockKind::OtherUser => crate::localized::text(language, "The remote {name}'s session is not active", &[("name", name.to_string())]),
    };
    let detail = match (lock, can_unlock) {
        (LockKind::OtherUser, _) => Text("Another user is on its display; input does not reach your apps."),
        (LockKind::ScreenLocked, false) => Text("Unlock it at the computer; its windows take no input meanwhile."),
        (LockKind::ScreenLocked, true) => Text("You can see its windows, but keyboard and mouse reach the lock screen."),
    };
    (headline, pick(language, detail).to_string())
}

/// The second line of the header while connected (`encodingDescription`): "HEVC · Low latency · Retina".
pub fn encoding_line(encoding: &EncodingProfile, language: Language) -> String {
    let codec = if encoding.codec == VideoCodec::Hevc { "HEVC" } else { "H.264" };
    let low_latency = encoding.low_latency.then(|| pick(language, Text("Low latency")));
    let scale = if encoding.scale == Scale::Native { "Retina" } else { "1x" };
    [Some(codec), low_latency, Some(scale)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

// MARK: Layout

/// The gap between window cards, and the width they may have (`GridItem(.adaptive(minimum: 200, maximum: 280), spacing: 20)`).
pub const CARD_GAP: f32 = 20.0;
pub const CARD_MIN_WIDTH: f32 = 200.0;
pub const CARD_MAX_WIDTH: f32 = 280.0;

/// How many window cards fit in `content_width`, and how wide each one is: as many as fit at the least width, widened to
/// share the row, but not beyond the greatest width.
pub fn card_columns(content_width: f32, scale: f64) -> (usize, f32) {
    let scale = crate::settings::ClientSettings::clamped_window_card_scale(scale) as f32;
    let minimum = CARD_MIN_WIDTH * scale;
    let maximum = CARD_MAX_WIDTH * scale;
    let count = (((content_width + CARD_GAP) / (minimum + CARD_GAP)).floor() as usize).max(1);
    let share = (content_width - (count - 1) as f32 * CARD_GAP) / count as f32;
    // Below the least width there is only the one column, as wide as the area is.
    (count, if share < minimum { share.max(0.0) } else { share.min(maximum) })
}

// MARK: Context menus

/// One line of a context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry<C> {
    Item(C, String),
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerCommand {
    Connect,
    Disconnect,
    /// Turns the control of administrator windows and User Account Control prompts on or off (W-136).
    ControlElevatedWindows,
    Forget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    Open,
    StopViewing,
    CloseRemote,
    QuitApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    Open,
    Quit,
}

fn item<C>(command: C, language: Language, text: Text) -> MenuEntry<C> {
    MenuEntry::Item(command, pick(language, text).to_string())
}

fn quit_item<C>(command: C, language: Language, app: &str) -> MenuEntry<C> {
    MenuEntry::Item(
        command,
        crate::localized::text(language, "Quit {app}", &[("app", app.to_string())]),
    )
}

/// The menu of a server in the sidebar: Disconnect while there is a connection to cancel, else Connect; a server that is
/// saved can also be forgotten. `controls_elevated`: `HostConnection::controls_elevated_windows`; the caller checks that line
/// while it is on.
pub fn server_menu(state: &State, is_saved: bool, controls_elevated: Option<bool>, language: Language) -> Vec<MenuEntry<ServerCommand>> {
    let mut entries = vec![if is_live(state) { item(ServerCommand::Disconnect, language, DISCONNECT) } else { item(ServerCommand::Connect, language, CONNECT) }];
    if is_live(state) && controls_elevated.is_some() {
        entries.push(item(ServerCommand::ControlElevatedWindows, language, Text("Control Administrator Windows")));
    }
    if is_saved {
        entries.push(MenuEntry::Separator);
        entries.push(item(ServerCommand::Forget, language, Text("Forget Server")));
    }
    entries
}

/// The menu of a window card: how it is opened (it is restored first when minimized), stopping to view it, and, for a
/// window that is not a display, closing it or quitting its app on the remote machine.
pub fn window_menu(is_open: bool, is_minimized: bool, is_display: bool, app_name: &str, has_app: bool, language: Language) -> Vec<MenuEntry<WindowCommand>> {
    let open = if is_minimized {
        Text("Restore and Open")
    } else if is_open {
        Text("Show")
    } else {
        Text("Open")
    };
    let mut entries = vec![item(WindowCommand::Open, language, open)];
    if is_open {
        entries.push(item(WindowCommand::StopViewing, language, STOP_VIEWING));
    }
    if !is_display {
        entries.push(MenuEntry::Separator);
        // Also for a window the server cannot send input to (W-45): the close it posts reaches an elevated window.
        entries.push(item(WindowCommand::CloseRemote, language, Text("Close on Remote Machine")));
        if has_app {
            entries.push(quit_item(WindowCommand::QuitApp, language, app_name));
        }
    }
    entries
}

/// The menu of an app tile: open it, and quit it while it runs.
pub fn app_menu(is_running: bool, app_name: &str, language: Language) -> Vec<MenuEntry<AppCommand>> {
    let mut entries = vec![item(AppCommand::Open, language, Text("Open"))];
    if is_running {
        entries.push(quit_item(AppCommand::Quit, language, app_name));
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_app(id: &str, name: &str) -> LaunchableApp {
        LaunchableApp { bundle_id: id.into(), name: name.into(), is_running: false, is_in_dock: true, modified_at: None }
    }

    fn search_window(id: u32, app: &str, title: &str) -> WindowInfo {
        WindowInfo { window_id: id, process_id: 1, bundle_id: Some("com.test.Editor".into()), app_name: app.into(), title: title.into(),
            frame: dm_protocol::Rect::new(0.0, 0.0, 100.0, 100.0), close_button_origin: None, close_button_bounds: None,
            button_background: None, display_id: None, is_minimized: None , is_frontmost: None, is_input_blocked: None }
    }

    #[test]
    fn search_restores_both_lists_for_empty_or_whitespace_queries_without_reordering() {
        let apps = vec![search_app("b", "Beta"), search_app("a", "Alpha")];
        let windows = vec![search_window(9, "Z", "Screen"), search_window(3, "B", ""), search_window(1, "A", "Notes")];
        for text in ["", "  ", "\u{3000}\t"] {
            let search = CatalogSearch::new(text);
            assert_eq!(search.apps(&apps).iter().map(|app| app.bundle_id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
            assert_eq!(search.windows(&windows).iter().map(|window| window.window_id).collect::<Vec<_>>(), [9, 3, 1]);
        }
    }

    #[test]
    fn search_matches_app_display_names_only_and_trims_case_insensitively() {
        let apps = vec![search_app("org.test.Hidden", "TEXT Editor"), search_app("org.test.Editor", "Browser"), search_app("notes", "日本語メモ")];
        assert_eq!(CatalogSearch::new("  eDiToR\u{3000}").apps(&apps).iter().map(|app| app.bundle_id.as_str()).collect::<Vec<_>>(), ["org.test.Hidden"]);
        assert_eq!(CatalogSearch::new("語メモ").apps(&apps)[0].bundle_id, "notes");
        assert!(CatalogSearch::new("org.test").apps(&apps).is_empty());
        assert!(CatalogSearch::new("missing").apps(&apps).is_empty());
        assert_eq!(CatalogSearch::new("").apps(&apps).len(), 3);
    }

    #[test]
    fn search_matches_window_app_or_title_including_displays_empty_titles_and_unicode() {
        let mut display = search_window(9, "Display", "Main SCREEN");
        display.display_id = Some(1);
        let windows = vec![display, search_window(4, "Editor", ""), search_window(2, "Browser", "EDITOR reference"),
            search_window(1, "日本語メモ", "設計📝.txt"), search_window(5, "Éditeur", "Résumé")];
        let ids = |query| CatalogSearch::new(query).windows(&windows).iter().map(|window| window.window_id).collect::<Vec<_>>();
        assert_eq!(ids(" editor "), [4, 2]);
        assert_eq!(ids("screen"), [9]);
        assert_eq!(ids("日本語"), [1]);
        assert_eq!(ids("📝"), [1]);
        assert_eq!(ids("ÉDITEUR"), [5]);
        assert_eq!(ids("résumé"), [5]);
        assert!(ids("com.test").is_empty());
        assert!(ids("missing").is_empty());
        assert_eq!(ids("").len(), windows.len());
        assert_eq!(windows[0].display_id, Some(1));
        assert_eq!(windows[1].title, "");
    }

    #[test]
    fn search_applies_to_each_catalog_snapshot_independently() {
        let search = CatalogSearch::new("notes");
        let apps = [search_app("notes", "Notes")];
        let first = [search_window(1, "Browser", "Docs")];
        let next = [search_window(2, "Notes", "New Document")];
        assert_eq!(search.apps(&apps).len(), 1);
        assert!(search.windows(&first).is_empty());
        assert_eq!(search.windows(&next)[0].window_id, 2);
        assert!(search.windows(&[]).is_empty());
        assert_eq!(first[0].title, "Docs");
    }

    #[test]
    fn scaled_cards_fit_rows_and_narrow_screens() {
        assert_eq!(card_columns(640.0, 0.5).0, 5);
        assert_eq!(card_columns(640.0, 1.0).0, 3);
        assert_eq!(card_columns(640.0, 2.0), (1, 560.0));
        assert_eq!(card_columns(345.0, 2.0), (1, 345.0));
        for scale in [0.5, 1.0, 2.0] {
            for width in [60.0, 100.0, 345.0, 640.0, 1200.0] {
                let (count, card) = card_columns(width, scale);
                assert!(count as f32 * card + (count - 1) as f32 * CARD_GAP <= width + 0.001);
            }
        }
    }

    const LANGUAGES: [Language; 2] = [Language::English, Language::Japanese];

    fn states() -> Vec<State> {
        vec![State::Connecting, State::Connected, State::Reconnecting { attempt: 3 }, State::Failed("no route".into()), State::Closed]
    }

    #[test]
    fn every_pill_is_in_both_languages_and_a_locked_screen_is_told_only_while_connected() {
        for state in states() {
            for lock in [None, Some(LockKind::ScreenLocked), Some(LockKind::OtherUser)] {
                let text = pill(&state, lock);
                assert!(text.is_translated(), "{text:?}");
            }
        }
        assert_eq!(pill(&State::Connected, Some(LockKind::ScreenLocked)), Text("Locked"));
        // The Mac client calls a session of another user connected: it is the banner that says more.
        assert_eq!(pill(&State::Connected, Some(LockKind::OtherUser)), Text("Connected"));
        assert_eq!(pill(&State::Closed, Some(LockKind::ScreenLocked)), Text("Not Connected"));
    }

    #[test]
    fn the_busy_text_counts_the_attempts_and_has_no_space_before_the_japanese_counter() {
        assert_eq!(busy_text(&State::Connecting, Language::Japanese).as_deref(), Some("接続中…"));
        assert_eq!(busy_text(&State::Reconnecting { attempt: 3 }, Language::English).as_deref(), Some("Reconnecting (attempt 3)…"));
        assert_eq!(busy_text(&State::Reconnecting { attempt: 3 }, Language::Japanese).as_deref(), Some("再接続中（3回目）…"));
        for state in [State::Connected, State::Failed("x".into()), State::Closed] {
            assert_eq!(busy_text(&state, Language::English), None);
        }
    }

    #[test]
    fn only_a_connection_that_is_alive_can_be_cancelled() {
        let live: Vec<bool> = states().iter().map(is_live).collect();
        assert_eq!(live, [true, true, true, false, false]);
    }

    #[test]
    fn a_failed_connection_shows_why_unless_the_connection_has_an_error_of_its_own() {
        let failed = State::Failed("no route".into());
        assert_eq!(error_text(None, &failed), Some("no route"));
        assert_eq!(error_text(Some("own"), &failed), Some("own"));
        assert_eq!(error_text(None, &State::Closed), None);
        assert_eq!(error_text(Some("own"), &State::Connected), Some("own"));
    }

    #[test]
    fn the_lock_banner_says_what_the_mac_clients_does() {
        let (headline, detail) = lock_text(LockKind::ScreenLocked, Some(ServerPlatform::Windows), true, Language::English);
        assert_eq!(headline, "The remote Windows PC is locked");
        assert_eq!(detail, "You can see its windows, but keyboard and mouse reach the lock screen.");
        let (_, detail) = lock_text(LockKind::ScreenLocked, Some(ServerPlatform::Windows), false, Language::English);
        assert_eq!(detail, "Unlock it at the computer; its windows take no input meanwhile.");
        let (headline, detail) = lock_text(LockKind::OtherUser, None, true, Language::English);
        assert_eq!(headline, "The remote Mac's session is not active");
        assert_eq!(detail, "Another user is on its display; input does not reach your apps.");
        let (headline, _) = lock_text(LockKind::OtherUser, Some(ServerPlatform::MacOs), false, Language::Japanese);
        assert_eq!(headline, "リモートのMacのセッションは非アクティブです");
        for lock in [LockKind::ScreenLocked, LockKind::OtherUser] {
            for can_unlock in [false, true] {
                for language in LANGUAGES {
                    let (headline, detail) = lock_text(lock, None, can_unlock, language);
                    assert!(!headline.is_empty() && !detail.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_encoding_line_names_the_codec_the_latency_mode_and_the_scale() {
        let encoding = EncodingProfile { codec: VideoCodec::Hevc, low_latency: true, scale: Scale::Native, max_frame_rate: 60 };
        assert_eq!(encoding_line(&encoding, Language::English), "HEVC · Low latency · Retina");
        assert_eq!(encoding_line(&encoding, Language::Japanese), "HEVC · 低遅延 · Retina");
        let encoding = EncodingProfile { codec: VideoCodec::H264, low_latency: false, scale: Scale::OneX, max_frame_rate: 30 };
        assert_eq!(encoding_line(&encoding, Language::English), "H.264 · 1x");
    }

    #[test]
    fn cards_share_the_row_between_the_least_and_the_greatest_width() {
        // One column below two minimum widths and a gap (420), then two.
        assert_eq!(card_columns(100.0, 1.0).0, 1);
        assert_eq!(card_columns(419.0, 1.0).0, 1);
        assert_eq!(card_columns(420.0, 1.0).0, 2);
        assert_eq!(card_columns(639.0, 1.0).0, 2);
        assert_eq!(card_columns(640.0, 1.0).0, 3);
        // One column takes the whole width up to the greatest, and no more.
        assert_eq!(card_columns(250.0, 1.0), (1, 250.0));
        assert_eq!(card_columns(400.0, 1.0), (1, 280.0));
        // Two columns share what is there.
        assert_eq!(card_columns(500.0, 1.0), (2, 240.0));
        // A very narrow area still has one column, at the width it has.
        let (count, width) = card_columns(150.0, 1.0);
        assert_eq!((count, width), (1, 150.0));
        for width in [420.0, 700.0, 1000.0, 1400.0] {
            let (count, card) = card_columns(width, 1.0);
            assert!((CARD_MIN_WIDTH..=CARD_MAX_WIDTH).contains(&card), "{width}: {card}");
            assert!(count as f32 * card + (count - 1) as f32 * CARD_GAP <= width + 0.01, "{width}");
        }
    }

    fn labels<C: Clone>(entries: &[MenuEntry<C>]) -> Vec<String> {
        entries.iter().map(|entry| match entry {
            MenuEntry::Item(_, label) => label.clone(),
            MenuEntry::Separator => "-".into(),
        }).collect()
    }

    #[test]
    fn the_server_menu_cancels_a_live_connection_and_forgets_only_a_saved_server() {
        for (state, expected) in [
            (State::Connecting, "接続を解除"),
            (State::Connected, "接続を解除"),
            (State::Reconnecting { attempt: 1 }, "接続を解除"),
            (State::Failed("x".into()), "接続"),
            (State::Closed, "接続"),
        ] {
            assert_eq!(labels(&server_menu(&state, false, None, Language::Japanese)), [expected], "{state:?}");
        }
        assert_eq!(labels(&server_menu(&State::Closed, true, None, Language::English)), ["Connect", "-", "Forget Server"]);
        assert_eq!(labels(&server_menu(&State::Connected, true, None, Language::Japanese)), ["接続を解除", "-", "サーバの登録を削除"]);
        // A PC that lets clients control administrator windows (W-136), on or off.
        for is_on in [false, true] {
            assert_eq!(labels(&server_menu(&State::Connected, true, Some(is_on), Language::English)),
                ["Disconnect", "Control Administrator Windows", "-", "Forget Server"]);
        }
    }

    #[test]
    fn the_window_menu_is_the_mac_clients() {
        let english = |is_open, is_minimized, is_display, has_app| labels(&window_menu(is_open, is_minimized, is_display, "Notes", has_app, Language::English));
        assert_eq!(english(false, false, false, true), ["Open", "-", "Close on Remote Machine", "Quit Notes"]);
        assert_eq!(english(true, false, false, true), ["Show", "Stop Viewing", "-", "Close on Remote Machine", "Quit Notes"]);
        assert_eq!(english(false, true, false, false), ["Restore and Open", "-", "Close on Remote Machine"]);
        // A display can only be opened and left.
        assert_eq!(english(true, false, true, true), ["Show", "Stop Viewing"]);
        assert_eq!(english(false, false, true, false), ["Open"]);
        assert_eq!(labels(&window_menu(true, true, false, "メモ", true, Language::Japanese)), ["復元して開く", "表示を終了", "-", "リモートマシンで閉じる", "メモを終了"]);
        let commands: Vec<WindowCommand> = window_menu(true, false, false, "Notes", true, Language::English)
            .into_iter()
            .filter_map(|entry| if let MenuEntry::Item(command, _) = entry { Some(command) } else { None })
            .collect();
        assert_eq!(commands, [WindowCommand::Open, WindowCommand::StopViewing, WindowCommand::CloseRemote, WindowCommand::QuitApp]);
    }

    #[test]
    fn the_app_menu_quits_only_a_running_app() {
        assert_eq!(labels(&app_menu(false, "Notes", Language::English)), ["Open"]);
        assert_eq!(labels(&app_menu(true, "Notes", Language::English)), ["Open", "Quit Notes"]);
        assert_eq!(labels(&app_menu(true, "メモ", Language::Japanese)), ["開く", "メモを終了"]);
    }

    #[test]
    fn tips_name_the_app_and_the_title() {
        assert_eq!(window_tip("Notes", "Shopping"), "Notes — Shopping");
        assert_eq!(window_tip("Notes", ""), "Notes");
        assert_eq!(launch_tip(Language::English, "Notes"), "Launch Notes on the remote machine");
        assert_eq!(launch_tip(Language::Japanese, "メモ"), "リモートマシンでメモを起動");
        assert_eq!(unlock_title(Language::Japanese, "windows-pc"), "windows-pcのロックを解除");
        assert_eq!(no_search_results(Language::English, "note"), "No Results for “note”");
        assert_eq!(no_search_results(Language::Japanese, "メモ"), "“メモ”の検索結果はありません");
    }

    #[test]
    fn six_digits_keep_digits_only() {
        assert_eq!(six_digits("123 456"), "123456");
        assert_eq!(six_digits("１２３-４５６"), "123456");
        assert_eq!(six_digits("12a34b5678"), "123456");
        assert_eq!(six_digits("7KQ2-M9XD"), "729");
        assert_eq!(six_digits(""), "");
    }

    #[test]
    fn every_word_is_in_both_languages() {
        for text in [
            SERVERS, APPS, REFRESH, DISCONNECT, CONNECT, CONNECT_TIP, ADD_SERVER, ADD_SERVER_ELLIPSIS, NO_SERVER_SELECTED, NO_SERVER_HINT, NO_WINDOWS, LOADING_WINDOWS,
            NO_WINDOWS_HINT, SEARCH_PROMPT, NO_SEARCH_RESULTS, NO_SEARCH_RESULTS_HINT, CLEAR_SEARCH, HIDE_SIDEBAR, SHOW_SIDEBAR, TAILNET, LOOK_FOR_PEERS, ON_TAILNET, CHOOSE_PEER,
            CONNECT_ELLIPSIS, PEER_AVAILABLE_HINT, PEER_UNAVAILABLE_HINT, MINIMIZED, OPEN_BADGE, STOP_VIEWING, DISMISS, OK, UNLOCK_BUTTON, OPEN_ENTIRE_SCREEN, ALLOW, NOT_NOW, SETTINGS, HOST, HOST_PROMPT, PORT, PAIRING_CODE, CODE_PROMPT,
            CODE_SAVED, CANCEL, ADD_SERVER_HINT, PAIRING_LINK_HINT, PASSWORD, UNLOCK, UNLOCK_NOTE, CODE, SIX_DIGIT_CODE, USE_PAIRING_CODE,
            USE_SIX_DIGIT_CODE, SAVED_CODE_NOTE,
        ] {
            assert!(text.is_translated(), "{text:?}");
        }
    }
}
