//! DeskMelt's own menu. Keep the order aligned with the Mac ClientMenuController.
use crate::localized::Text;
use crate::overlay::Language;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    StopViewing,
    CopyPicture,
    SavePicture,
    Pin,
    Ghost,
    LocalInput,
    ShowServers,
    Settings,
    /// The welcome tutorial (G-76 / W-101).
    ShowTutorial,
    /// The shortcut sheet (G-76 / W-101).
    Shortcuts,
    GamepadDirect,
    GamepadProfile(uuid::Uuid),
    /// The window's server's chosen desktop widgets in a panel (G-102 / W-127), or the choosing first.
    ShowWidgets,
    Launch { connection: u32, bundle_id: String },
}

impl Command {
    /// Reserved Windows shortcut text displayed beside the item, matching Mac's `ClientMenuShortcuts`.
    pub fn shortcut(&self) -> Option<&'static str> {
        match self {
            Self::StopViewing => Some("Ctrl+Alt+Shift+W"),
            Self::CopyPicture => Some("Ctrl+Alt+Shift+C"),
            Self::SavePicture => Some("Ctrl+Alt+Shift+S"),
            Self::Pin => Some("Ctrl+Alt+Shift+T"),
            Self::LocalInput => Some("Ctrl+Alt+Shift+J"),
            Self::ShowWidgets => Some("Ctrl+Alt+Shift+G"),
            Self::Ghost | Self::ShowServers | Self::Settings | Self::ShowTutorial | Self::Shortcuts | Self::Launch { .. } | Self::GamepadDirect
            | Self::GamepadProfile(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Separator,
    Item { title: String, command: Option<Command>, enabled: bool, checked: bool, children: Vec<Entry> },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowState {
    pub pinned: bool,
    pub ghosted: bool,
    pub local_input: bool,
    pub supports_virtual_gamepad: bool,
    pub sends_controller_directly: bool,
    pub gamepad_profile: Option<uuid::Uuid>,
    /// The window's server offers its desktop widgets (`ServerCapability::Widgets`): the menu has "Show Widgets".
    pub has_widgets: bool,
}

pub struct App {
    pub name: String,
    pub bundle_id: String,
    pub launching: bool,
}
pub struct Server {
    pub connection: u32,
    pub name: String,
    pub apps: Vec<App>,
}

/// A missing window disables its operations; the navigation commands stay available.
pub fn entries(window: Option<WindowState>, servers: &[Server], language: Language) -> Vec<Entry> {
    entries_with_profiles(window, servers, language, &crate::gamepad_keys::GamepadProfile::built_ins())
}

/// The same menu with the platform's saved controller profiles (including custom ones).
pub fn entries_with_profiles(window: Option<WindowState>, servers: &[Server], language: Language, profiles: &[crate::gamepad_keys::GamepadProfile]) -> Vec<Entry> {
    let text = |sentence: Text| sentence.get(language).to_string();
    let item = |sentence: Text, command, enabled, checked| Entry::Item {
        title: text(sentence),
        command: Some(command),
        enabled,
        checked,
        children: vec![],
    };
    let has_window = window.is_some();
    let state = window.unwrap_or_default();
    let mut apps = vec![];
    for server in servers.iter().filter(|server| !server.apps.is_empty()) {
        apps.push(Entry::Item {
            title: server.name.clone(),
            command: None,
            enabled: false,
            checked: false,
            children: vec![],
        });
        for app in &server.apps {
            apps.push(Entry::Item {
                title: app.name.clone(),
                command: Some(Command::Launch { connection: server.connection, bundle_id: app.bundle_id.clone() }),
                enabled: !app.launching,
                checked: false,
                children: vec![],
            });
        }
    }
    let can_launch = apps.iter().any(|entry| matches!(entry, Entry::Item { enabled: true, .. }));
    // Shown disabled when the server has no virtual controller, as the Mac's `ClientMenuController` does.
    let mut controller = vec![
        item(Text("Send as Game Controller"), Command::GamepadDirect, has_window && state.supports_virtual_gamepad,
            state.supports_virtual_gamepad && state.sends_controller_directly),
        Entry::Separator,
    ];
    for profile in profiles {
        // Only the built-in names are translated: a custom profile keeps the name its user gave.
        let title = match profile.name.as_str() {
            "Arrow Keys and Z/X" => text(Text("Arrow Keys and Z/X")),
            "Novel Game" => text(Text("Novel Game")),
            _ => profile.name.clone(),
        };
        controller.push(Entry::Item { title, command: Some(Command::GamepadProfile(profile.id)), enabled: has_window,
            checked: state.gamepad_profile.unwrap_or(crate::gamepad_keys::GamepadProfile::ARROW_KEYS_ID) == profile.id, children: vec![] });
    }
    vec![
        item(Text("Stop Viewing Window"), Command::StopViewing, has_window, false),
        item(Text("Copy Window Picture"), Command::CopyPicture, has_window, false),
        item(Text("Save Window Picture"), Command::SavePicture, has_window, false),
        Entry::Separator,
        item(Text("Keep Window on Top"), Command::Pin, has_window, state.pinned),
        item(Text("Fade Window While Inactive"), Command::Ghost, has_window, state.ghosted),
        Entry::Separator,
        item(Text("Use This PC's Input Method"),
            Command::LocalInput,
            has_window,
            state.local_input,
        ),
        Entry::Item { title: text(Text("Game Controller")), command: None, enabled: has_window, checked: false, children: controller },
        Entry::Separator,
    ]
    .into_iter()
    .chain(state.has_widgets.then(|| item(Text("Show Widgets"), Command::ShowWidgets, true, false)))
    .chain([
        item(Text("Show Servers"), Command::ShowServers, true, false),
        Entry::Item {
            title: text(Text("Launch App")),
            command: None,
            enabled: can_launch,
            checked: false,
            children: apps,
        },
        Entry::Separator,
        item(Text("Settings…"), Command::Settings, true, false),
        Entry::Separator,
        item(Text("Show Tutorial…"), Command::ShowTutorial, true, false),
        item(Text("Shortcuts"), Command::Shortcuts, true, false),
    ])
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_menu_disables_unsupported_direct_mode_and_checks_the_saved_profile() {
        let state = WindowState { supports_virtual_gamepad: true, sends_controller_directly: true,
            gamepad_profile: Some(crate::gamepad_keys::GamepadProfile::WASD_ID), ..Default::default() };
        let menu = entries(Some(state), &[], Language::English);
        let children = menu.iter().find_map(|entry| match entry {
            Entry::Item { title, children, .. } if title == "Game Controller" => Some(children), _ => None,
        }).unwrap();
        assert!(matches!(&children[0], Entry::Item { command: Some(Command::GamepadDirect), checked: true, .. }));
        assert!(children.iter().any(|entry| matches!(entry, Entry::Item { command: Some(Command::GamepadProfile(id)), checked: true, .. } if *id == crate::gamepad_keys::GamepadProfile::WASD_ID)));
        // Without a virtual controller the item stays, disabled and unchecked, as on the Mac.
        let state = WindowState { sends_controller_directly: true, ..Default::default() };
        let menu = entries(Some(state), &[], Language::English);
        let children = menu.iter().find_map(|entry| match entry {
            Entry::Item { title, children, .. } if title == "Game Controller" => Some(children), _ => None,
        }).unwrap();
        assert!(matches!(&children[0], Entry::Item { command: Some(Command::GamepadDirect), enabled: false, checked: false, .. }));
        assert!(matches!(&children[1], Entry::Separator));
    }
    #[test]
    fn menu_matches_mac_order_and_has_no_quit_or_global_settings() {
        for language in [Language::English, Language::Japanese] {
            let entries = entries(None, &[], language);
            let commands: Vec<_> = entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Item { command, .. } => command.clone(),
                    _ => None,
                })
                .collect();
            assert_eq!(
                commands,
                vec![
                    Command::StopViewing,
                    Command::CopyPicture,
                    Command::SavePicture,
                    Command::Pin,
                    Command::Ghost,
                    Command::LocalInput,
                    Command::ShowServers,
                    Command::Settings,
                    Command::ShowTutorial,
                    Command::Shortcuts
                ]
            );
            // The Mac's separators: after Save Window Picture, Fade Window, Game Controller, Launch App and Settings.
            assert_eq!(entries.iter().filter(|entry| matches!(entry, Entry::Separator)).count(), 5);
            for entry in &entries[..8] {
                if let Entry::Item { enabled, .. } = entry {
                    assert!(!enabled);
                }
            }
        }
    }
    #[test]
    fn normal_windows_and_displays_share_window_actions_and_check_states() {
        let menu =
            entries(Some(WindowState { pinned: true, ghosted: false, local_input: true, ..Default::default() }), &[], Language::English);
        assert!(matches!(&menu[0], Entry::Item { enabled: true, command: Some(Command::StopViewing), .. }));
        assert!(matches!(&menu[4], Entry::Item { checked: true, .. }));
        assert!(matches!(&menu[5], Entry::Item { checked: false, .. }));
        assert!(matches!(&menu[7], Entry::Item { checked: true, .. }));
    }
    #[test]
    fn show_widgets_comes_only_from_a_server_that_offers_them_after_the_game_controller() {
        let commands = |state: WindowState| -> Vec<Command> {
            entries(Some(state), &[], Language::English).into_iter()
                .filter_map(|entry| match entry { Entry::Item { command, .. } => command, _ => None }).collect()
        };
        assert!(!commands(WindowState::default()).contains(&Command::ShowWidgets));
        let shown = commands(WindowState { has_widgets: true, ..Default::default() });
        let at = shown.iter().position(|command| *command == Command::ShowWidgets).unwrap();
        assert_eq!(shown[at + 1], Command::ShowServers);
        assert_eq!(shown[at - 1], Command::LocalInput);
    }
    #[test]
    fn launches_are_grouped_by_server_and_in_flight_apps_are_disabled() {
        let servers = vec![
            Server {
                connection: 3,
                name: "One".into(),
                apps: vec![App { name: "Notes".into(), bundle_id: "notes".into(), launching: true }],
            },
            Server {
                connection: 4,
                name: "Two".into(),
                apps: vec![App { name: "Notes".into(), bundle_id: "notes".into(), launching: false }],
            },
        ];
        let menu = entries(None, &servers, Language::English);
        let Entry::Item { enabled, children, .. } = menu.iter().find(|entry| matches!(entry, Entry::Item { title, .. } if title == "Launch App")).unwrap() else { panic!() };
        assert!(*enabled);
        assert!(matches!(&children[1], Entry::Item { enabled: false, .. }));
        assert!(matches!(
            &children[3],
            Entry::Item { command: Some(Command::Launch { connection: 4, .. }), enabled: true, .. }
        ));
    }
    #[test]
    fn shortcuts_match_mac_client_menu_commands() {
        assert_eq!(Command::StopViewing.shortcut(), Some("Ctrl+Alt+Shift+W"));
        assert_eq!(Command::CopyPicture.shortcut(), Some("Ctrl+Alt+Shift+C"));
        assert_eq!(Command::SavePicture.shortcut(), Some("Ctrl+Alt+Shift+S"));
        assert_eq!(Command::Pin.shortcut(), Some("Ctrl+Alt+Shift+T"));
        assert_eq!(Command::LocalInput.shortcut(), Some("Ctrl+Alt+Shift+J"));
        assert_eq!(Command::ShowWidgets.shortcut(), Some("Ctrl+Alt+Shift+G"));
        assert_eq!(Command::Ghost.shortcut(), None);
        assert_eq!(Command::ShowServers.shortcut(), None);
        assert_eq!(Command::Settings.shortcut(), None);
        assert_eq!(Command::Launch { connection: 1, bundle_id: "x".into() }.shortcut(), None);
    }
}
