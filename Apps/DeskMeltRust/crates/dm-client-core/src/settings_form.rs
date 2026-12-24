//! The settings window's content (`DMClientUI/ClientSettingsView.swift`), without the window: which setting is on which
//! page, how it is shown (a check box, a choice, a slider), its words in English and Japanese, and how a value from the
//! control goes into `ClientSettings` and back. The pages and their order are the Mac client's (General, Keyboard,
//! Display, Servers, About; no Permissions page, since Windows has nothing to allow), and so are the words wherever the
//! setting is the same. Window borders apply immediately; Windows title-bar style applies to new windows.

use dm_protocol::{AudioMode, StreamPriority};

use crate::keys::{KeyboardLayout, MacModifierMapping, ShortcutScope, SystemShortcut};
use crate::settings::{
    CloseButtonAction, ClientSettings, GHOSTED_WINDOW_OPACITY_RANGE, OverlayCorner, StatisticsStyle, WindowBorder, WindowsTitleBar,
};

/// A sentence of the client's UI: its English text, translated through the catalog (G-83 A2).
pub use crate::localized::Text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Keyboard,
    /// The connected controllers and the game controller profiles (W-125): lists and buttons, so the window builds it itself.
    GameController,
    Display,
    /// The statistics overlay (it had the top of the Display page and stood out).
    Statistics,
    /// The saved servers: a list with a button each, so the window builds it itself.
    Servers,
    /// Registering the MCP server with AI tools: buttons only, so the window builds it itself.
    Mcp,
    /// Updating the app (W-133): built by the window, and only shown by an installed copy, which can update itself.
    Updates,
    About,
}

pub const PAGES: [Page; 9] =
    [Page::General, Page::Keyboard, Page::GameController, Page::Display, Page::Statistics, Page::Servers, Page::Mcp, Page::Updates, Page::About];

impl Page {
    /// The symbol beside the page's name in the sidebar: a character of Segoe MDL2 Assets (the Mac's SF Symbols).
    pub fn glyph(self) -> char {
        match self {
            Page::General => '\u{E713}',
            Page::Keyboard => '\u{E765}',
            Page::GameController => '\u{E7FC}',
            Page::Display => '\u{E7F4}',
            Page::Statistics => '\u{E9D2}',
            Page::Servers => '\u{E839}',
            Page::Mcp => '\u{E756}',
            Page::Updates => '\u{E895}',
            Page::About => '\u{E946}',
        }
    }

    pub fn title(self) -> Text {
        match self {
            Page::General => Text("General"),
            Page::Keyboard => Text("Keyboard"),
            Page::GameController => Text("Game Controller"),
            Page::Display => Text("Display"),
            Page::Statistics => Text("Statistics"),
            Page::Servers => Text("Servers"),
            Page::Mcp => Text("MCP"),
            Page::Updates => Text("Updates"),
            Page::About => Text("About"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Audio,
    Clipboard,
    Files,
    Notifications,
    CloseButton,
    VideoQuality,
    LocalInput,
    KeyboardLayout,
    /// The "Identify Keyboard" page (like the Keyboard Setup Assistant of macOS): a button that opens it, no value.
    IdentifyKeyboard,
    ModifierMapping,
    /// The key mapping page (W-87 B4): a button that opens it, no value.
    KeyMapping,
    /// Where one system shortcut goes: this PC, entire screens only, or every window (G-66).
    ShortcutScope(SystemShortcut),
    Statistics,
    StatisticsStyle,
    StatisticsCorner,
    Diagnostics,
    WindowBorder,
    FadeOpacity,
    WindowsTitleBar,
    /// The corner of the menu button the viewer draws over windows of Windows servers (also in that button's menu).
    ViewerMenuButtonCorner,
    TaskbarApps,
    /// The welcome tutorial opens at launch (G-76 / W-101).
    WelcomeAtLaunch,
    /// Opens the welcome tutorial: a button, no value.
    ShowTutorial,
    /// Shows the hints again: a button that empties `seen_hints`.
    ResetHints,
}

/// The picture under a choice that shows the option chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    /// One `settings_thumbnail` picture per option, in the order of the choices.
    Thumbnails(&'static [&'static str]),
    /// The keyboard of the layout chosen (`keyboard_layout_preview`).
    Keyboard,
    /// The Ctrl and Win keys and the Mac keys they send (`modifier_mapping_preview`).
    ModifierKeys,
    /// An inactive window at the opacity the slider is at, behind the active one (a slider, not a choice).
    FadedWindow,
}

/// What the PC's Ctrl and Win keys are for option `index` of the modifier choice (`MODIFIERS`): `[(PC key, Mac key)]`. The names
/// are words, as the choices are, because the fonts of a dialog have no glyph for ⌃ and ⌘.
pub fn modifier_mapping_preview(index: i32) -> [(&'static str, &'static str); 2] {
    if index == 1 { [("Ctrl", "Control"), ("Win", "Command")] } else { [("Ctrl", "Command"), ("Win", "Control")] }
}

/// The layout the keyboard picture draws for option `index` of the layout choice (`LAYOUT`: Automatic, JIS, ANSI, ISO); `None`
/// for Automatic, which is drawn as half of ANSI next to half of JIS.
pub fn keyboard_layout_preview(index: i32) -> Option<crate::keyboard_diagram::Layout> {
    use crate::keyboard_diagram::Layout;
    match index {
        1 => Some(Layout::Jis),
        2 => Some(Layout::Ansi),
        3 => Some(Layout::Iso),
        _ => None,
    }
}

/// The gap between cards, the padding inside one and the height of its name, in DIPs.
pub const CARD_GAP: i32 = 8;
pub const CARD_PADDING: i32 = 6;
pub const CARD_LABEL_HEIGHT: i32 = 22;

/// How big the cards of a choice are when its options are shown as pictures to click (the Mac's Appearance-style row), in DIPs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardMetrics {
    /// One card's width: the cards and the gaps between them fill the row.
    pub width: i32,
    pub picture_width: i32,
    pub picture_height: i32,
    /// One card's height: the picture and the name under it.
    pub height: i32,
}

/// The size of the cards of a field with `count` options in a row `content_width` wide; `None` for a field that has no row of
/// cards (it keeps its combo box: the ones whose picture is a key row or a slider's).
pub fn card_metrics(preview: Option<Preview>, count: usize, content_width: i32) -> Option<CardMetrics> {
    use crate::keyboard_diagram;
    if count == 0 {
        return None;
    }
    // Never wider than a card of a row of three: two cards would otherwise fill the row and be far larger than the rest.
    let widest = (content_width - CARD_GAP * 2) / 3;
    let width = ((content_width - CARD_GAP * (count as i32 - 1)) / count as i32).min(widest);
    let picture_width = width - 2 * CARD_PADDING;
    let picture_height = match preview? {
        Preview::Thumbnails(_) => picture_width * 100 / 160,
        Preview::Keyboard => (f64::from(picture_width) * keyboard_diagram::ROW_COUNT as f64 / keyboard_diagram::UNITS_WIDE).round() as i32,
        Preview::ModifierKeys | Preview::FadedWindow => return None,
    };
    Some(CardMetrics { width, picture_width, picture_height, height: CARD_PADDING * 2 + picture_height + CARD_LABEL_HEIGHT })
}

/// What the three choices of a shortcut row mean, as pictures with their names (the legend above the rows): `(picture, name)` in
/// the order of the choices (`SCOPES`).
pub fn scope_legend() -> [(&'static str, Text); 3] {
    [("scopeLocal", SCOPES[0]), ("scopeEntireScreen", SCOPES[1]), ("scopeAlways", SCOPES[2])]
}

/// The keys of a shortcut row as key caps for the Windows settings (graphical settings): the label's text says what it does.
pub fn shortcut_caps(shortcut: SystemShortcut) -> &'static [&'static str] {
    match shortcut {
        SystemShortcut::InputSource => &["Ctrl", "Space"],
        SystemShortcut::AppSwitcher => &["Alt", "Tab"],
        SystemShortcut::WindowsKey => &["Win"],
    }
}

/// What a shortcut row's label says besides its keys: the part after "Keys: ", or the whole label ("Windows Key").
pub fn shortcut_description(label: &str) -> &str {
    label.split_once(": ").map_or(label, |(_, description)| description)
}

/// How a field is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// A check box: 0 or 1.
    Toggle,
    /// A drop-down list: the index of the choice.
    Choice(&'static [Text]),
    /// A slider in percent, in steps of `step` from `min`.
    Percent { min: i32, max: i32, step: i32 },
    /// A push button with this caption, for a row that opens something and holds no value.
    Button(Text),
}

impl Control {
    /// `value` moved to the nearest step the slider has (and into its range).
    pub fn snap(self, value: i32) -> i32 {
        match self {
            Control::Percent { min, max, step } => (min + (value.clamp(min, max) - min + step / 2) / step * step).min(max),
            _ => value,
        }
    }
}

/// One row of a page: the control, its label, a heading above it where the Mac client starts a section with one, and a
/// note under it where the Mac client has a footer.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub field: Field,
    pub label: Text,
    pub header: Option<Text>,
    pub note: Option<Text>,
}

const fn item(field: Field, label: Text) -> Item {
    Item { field, label, header: None, note: None }
}

const fn noted(field: Field, label: Text, note: Text) -> Item {
    Item { field, label, header: None, note: Some(note) }
}

/// `row` under a heading.
const fn headed(header: Text, row: Item) -> Item {
    Item { header: Some(header), ..row }
}

// The Servers page (`ServerSettingsList`).
pub const NO_SAVED_SERVERS: Text = Text("No saved servers.");
pub const FORGET: Text = Text("Forget");
pub const SERVERS_NOTE: Text = Text("Forgetting a server disconnects it and deletes its pairing code from Credential Manager.");
// The key mapping page (`KeyRemapSettingsView`, W-87 B4): the texts the Mac and iPad have are theirs word for word.
pub const KEY_MAPPING_BACK: Text = Text("Back");
pub const KEY_MAPPING_EDIT: Text = Text("Edit…");
pub const KEY_MAPPING_MAC_SERVERS: Text = Text("Mac Servers");
pub const KEY_MAPPING_WINDOWS_SERVERS: Text = Text("Windows Servers");
pub const KEY_MAPPING_NOTE: Text = Text("Send a key of this PC's keyboard as another key, for the servers of each kind. Caps Lock and the modifier keys cannot be mapped. While a window types with this PC's input method, the keys that type are left to it.");
pub const NO_KEYS_MAPPED: Text = Text("No keys are mapped.");
pub const ADD_MAPPING: Text = Text("Add Mapping…");
// A short button on each row (the Mac has a trash icon, which is a label of "Delete Mapping" there).
pub const REMOVE_MAPPING: Text = Text("Remove");
pub const PRESS_KEY_TO_MAP: Text = Text("Press the key to map.");
pub const PRESS_KEY_TO_SEND: Text = Text("Press the key to send (with its modifiers), or choose one:");
pub const KEY_CANNOT_BE_MAPPED: Text = Text("This key cannot be mapped (modifier keys and Caps Lock).");
pub const KEY_CANNOT_BE_ITSELF: Text = Text("A key cannot be sent as itself.");
pub const KEY_MAPPING_CANCEL: Text = Text("Cancel");

// "Identify Keyboard" (G-69 on Windows): the wording of the Apple catalog.
pub const IDENTIFY_KEYBOARD: Text = Text("Identify Keyboard");
pub const IDENTIFY_BUTTON: Text = Text("Identify…");
pub const SHOW_TUTORIAL_BUTTON: Text = Text("Show…");
pub const RESET_HINTS_BUTTON: Text = Text("Show Again");
pub const IDENTIFY_RIGHT_OF_LEFT_SHIFT: Text = Text("Press the key immediately to the right of the Shift key on the left side of the keyboard.");
pub const IDENTIFY_LEFT_OF_RIGHT_SHIFT: Text = Text("Press the key immediately to the left of the Shift key on the right side of the keyboard.");
pub const IDENTIFY_WRONG_KEY: Text = Text("That is not the key. Press it again.");
/// Said at the top of the page when it came up by itself: a settings window that opens on its own does not say why.
pub const IDENTIFY_WHY: Text = Text("DeskMelt would like to know what kind of keyboard this PC has, so that the remote machine types the keys printed on it. This is asked once; you can do it again from Settings › Keyboard.");
pub const IDENTIFY_START_OVER: Text = Text("Start Over");
/// Forgets the kept result (or that it was skipped) of this PC's keyboard (G-98).
pub const IDENTIFY_FORGET: Text = Text("Forget Result");
pub const IDENTIFY_DONE: Text = Text("Done");
pub const IDENTIFY_SKIP: Text = Text("Skip");
/// The page is not waiting for a key (no key for a minute, or it was not in front): the keys are the system's again.
pub const IDENTIFY_PAUSED: Text = Text("The keyboard is not being read. Choose Start Over to begin again.");

/// What the settings call a result of "Identify Keyboard" (the names of the layout choices, or that the keyboard was skipped).
pub fn identification_name(result: Option<crate::keyboard_identification::KeyboardIdentificationResult>) -> Text {
    use crate::keyboard_identification::KeyboardIdentificationResult::{Ansi, Iso, Jis, Skipped};
    match result {
        Some(Jis) => LAYOUT[1],
        Some(Ansi) => LAYOUT[2],
        Some(Iso) => LAYOUT[3],
        Some(Skipped) => Text("Skipped"),
        None => Text("Not Identified"),
    }
}

pub const IDENTIFY_CONNECTED_KEYBOARD: Text = Text("Connected Keyboard");

/// "This keyboard is JIS (Japanese)."
pub fn identify_result(language: crate::overlay::Language, name: &str) -> String {
    crate::localized::text(language, "This keyboard is {name}.", &[("name", name.to_string())])
}
pub const KEY_MAPPING_USE_KEY: Text = Text("Use This Key");
/// The modifiers a rule may send with its key, as the words of the screen (the dialogs' font has no ⌃⌥⇧⌘).
pub const KEY_MAPPING_MODIFIERS: [Text; 4] = [Text("Control"), Text("Option"), Text("Shift"), Text("Command")];
pub const KEY_MAPPING_JIS_HINT: Text = Text("To map 半角/全角, run Identify Keyboard, set Keyboard Layout to JIS, or press 変換 first.");

/// "{key} is sent as:" (the Mac's "%@ is sent as:").
pub fn key_is_sent_as(language: crate::overlay::Language, key: &str) -> String {
    crate::localized::text(language, "{key} is sent as:", &[("key", key.to_string())])
}

// The Updates page (the Mac's `UpdateSettingsView`).
pub const CURRENT_VERSION: Text = Text("Current Version");
pub const LAST_CHECKED: Text = Text("Last Checked");
pub const NEVER: Text = Text("Never");
pub const CHECK_FOR_UPDATES: Text = Text("Check for Updates…");
pub const CHECK_AUTOMATICALLY: Text = Text("Check for Updates Automatically");
pub const UPDATES_NOTE: Text =
    Text("Clients and servers of different versions may be unable to connect. Update DeskMelt on all your devices together.");

// The About page (`AboutSettings`).
pub const ABOUT_TAGLINE: Text = Text("Windows of your other computers, side by side with your own.");

/// "Version {version} · Protocol {protocol}".
pub fn about_version(language: crate::overlay::Language, version: &str, protocol: u16) -> String {
    crate::localized::text(language, "Version {version} · Protocol {protocol}", &[("version", version.to_string()), ("protocol", protocol.to_string())])
}

const SHORTCUT_NOTE: Text = Text("Shortcuts set to Remote go to the remote machine instead of working on this PC. Every other key goes to the remote machine. Ctrl+Alt+Shift shortcuts always stay with DeskMelt. The Windows key is sent only to Windows servers.");

/// The rows of a page, top to bottom. The Servers and About pages have none: the window builds them.
pub fn items(page: Page) -> Vec<Item> {
    match page {
        Page::General => vec![
            noted(
                Field::Audio,
                Text("Sound"),
                Text("Windows and macOS separate sound differently: the apps of the open windows play, or the whole remote machine."),
            ),
            noted(
                Field::Clipboard,
                Text("Share Clipboard"),
                Text("Text, rich text and images. Items that password managers mark as private are never shared."),
            ),
            noted(
                Field::Files,
                Text("Transfer Files"),
                Text("Drop files on a remote window to send them, and drag files out of it. Files the app there does not take are saved in the remote machine's save folder."),
            ),
            noted(
                Field::Notifications,
                Text("Show Remote Notifications"),
                Text("Notifications that appear on a remote machine are shown here. Click one to open the app that sent it."),
            ),
            noted(
                Field::CloseButton,
                Text("Close Button"),
                Text("Stop Viewing leaves the window open on the remote machine."),
            ),
            noted(
                Field::VideoQuality,
                Text("Video Quality"),
                Text("Standard lowers the resolution of large windows when the server is busy; High keeps it. Low always uses 1x and half the data: faster on slow networks."),
            ),
            item(Field::WelcomeAtLaunch, Text("Show Tutorial at Launch")),
            item(Field::ShowTutorial, Text("Tutorial")),
            noted(
                Field::ResetHints,
                Text("Hints"),
                Text("Hints explain a screen the first time it appears."),
            ),
        ],
        Page::Keyboard => vec![
            headed(
                Text("Input"),
                noted(
                    Field::LocalInput,
                    Text("Use This PC's Input Method"),
                    Text("New windows type with this PC's input method instead of the remote machine's, from the next window you open. Each window can be changed from the DeskMelt menu (Ctrl+Alt+Shift+J)."),
                ),
            ),
            headed(Text("Keyboard"), item(Field::KeyboardLayout, Text("Keyboard Layout"))),
            // The note belongs to the layout and the result below it; the row itself says which keyboard was found (`settings_window`).
            noted(
                Field::IdentifyKeyboard,
                IDENTIFY_KEYBOARD,
                Text("The layout of this PC's keyboard, so that the remote machine types the keys printed on it. Automatic recognises a Japanese keyboard by a key only it has, and otherwise uses the layout found by Identify Keyboard or what Windows says. Takes effect when you connect."),
            ),
            headed(Text("Keys"), item(Field::KeyMapping, Text("Key Mapping"))),
            noted(
                Field::ModifierMapping,
                Text("Ctrl and Win on a Mac"),
                Text("To a Mac server, Ctrl is Command and Win is Control (Ctrl+C copies), or the keys keep their own names. A Windows server always gets Ctrl and Win."),
            ),
            headed(
                Text("Shortcuts"),
                item(Field::ShortcutScope(SystemShortcut::InputSource), Text("Ctrl+Space: Switch Input Method")),
            ),
            item(Field::ShortcutScope(SystemShortcut::AppSwitcher), Text("Alt+Tab: Switch Apps")),
            noted(Field::ShortcutScope(SystemShortcut::WindowsKey), Text("Windows Key"), SHORTCUT_NOTE),
        ],
        Page::Statistics => vec![
            item(Field::Statistics, Text("Show Statistics Overlay")),
            item(Field::StatisticsStyle, Text("Detail")),
            item(Field::StatisticsCorner, Text("Position")),
            noted(
                Field::Diagnostics,
                Text("Show Diagnostics"),
                Text("Compact shows frame rate and latency (Ctrl+Alt+Shift+I). Detailed adds bandwidth, sound and server statistics. Diagnostics add capture details for troubleshooting."),
            ),
        ],
        Page::Display => vec![
            noted(
                Field::WindowBorder,
                Text("Window Border"),
                Text("A thin inner border distinguishes remote windows. Color per Server matches the dot beside the server name."),
            ),
            noted(
                Field::FadeOpacity,
                Text("Faded Window Opacity"),
                Text("How visible a remote window stays while another window is active, when Fade Window While Inactive is on (DeskMelt). Open windows change at once."),
            ),
            noted(
                Field::WindowsTitleBar,
                Text("Windows Title Bar"),
                Text("For windows of Windows servers, from the next window you open. Windows Title Bar Only keeps local moving and resizing. Minimize/maximize act remotely; an identified × follows the Close Button setting."),
            ),
            // Windows only: no other client draws a menu button over a remote window (ux-parity.md).
            item(Field::ViewerMenuButtonCorner, Text("Menu Button Position (Windows Servers)")),
            noted(
                Field::TaskbarApps,
                Text("Show Remote Apps in the Taskbar"),
                Text("Each remote app gets its own taskbar button and icon. From the next window you open."),
            ),
        ],
        Page::GameController | Page::Servers | Page::Mcp | Page::Updates | Page::About => Vec::new(),
    }
}

const AUDIO: &[Text] = &[Text("No Sound"), Text("Apps of Open Windows"), Text("Entire Remote Machine")];
const CLOSE: &[Text] = &[Text("Stop Viewing"), Text("Close on Remote Machine")];
const QUALITY: &[Text] = &[Text("Standard"), Text("High"), Text("Low")];
const LAYOUT: &[Text] = &[Text("Automatic"), Text("JIS (Japanese)"), Text("ANSI (US)"), Text("ISO (International)")];
// Written out: the fonts of a dialog have no glyph for ⌃ (it showed as ^).
const MODIFIERS: &[Text] = &[
    Text("Ctrl is Command, Win is Control"),
    Text("Ctrl is Control, Win is Command"),
];
const SCOPES: &[Text] = &[Text("This PC"), Text("Remote in Entire Screens"), Text("Always Remote")];
const STYLE: &[Text] = &[Text("Compact"), Text("Detailed")];
const CORNER: &[Text] = &[Text("Top Left"), Text("Top Right"), Text("Bottom Left"), Text("Bottom Right")];
const BORDER: &[Text] = &[Text("Off"), Text("Accent Color"), Text("Color per Server")];
const TITLE_BAR: &[Text] = &[Text("Title Bar of This PC Above"), Text("Windows Title Bar Only")];

/// The option of `CORNER` for a corner.
fn corner_index(corner: OverlayCorner) -> i32 {
    match corner {
        OverlayCorner::TopLeading => 0,
        OverlayCorner::TopTrailing => 1,
        OverlayCorner::BottomLeading => 2,
        OverlayCorner::BottomTrailing => 3,
    }
}

/// The corner of option `index` of `CORNER`; `None` for a value the choice cannot have.
fn corner_at(index: i32) -> Option<OverlayCorner> {
    match index {
        0 => Some(OverlayCorner::TopLeading),
        1 => Some(OverlayCorner::TopTrailing),
        2 => Some(OverlayCorner::BottomLeading),
        3 => Some(OverlayCorner::BottomTrailing),
        _ => None,
    }
}

/// The faded opacity moves in steps of 5%, as the Mac client's slider does.
const OPACITY_STEP: i32 = 5;

impl Field {
    pub fn control(self) -> Control {
        match self {
            Field::Audio => Control::Choice(AUDIO),
            Field::CloseButton => Control::Choice(CLOSE),
            Field::VideoQuality => Control::Choice(QUALITY),
            Field::KeyboardLayout => Control::Choice(LAYOUT),
            Field::ModifierMapping => Control::Choice(MODIFIERS),
            Field::ShortcutScope(_) => Control::Choice(SCOPES),
            Field::KeyMapping => Control::Button(KEY_MAPPING_EDIT),
            Field::IdentifyKeyboard => Control::Button(IDENTIFY_BUTTON),
            Field::ShowTutorial => Control::Button(SHOW_TUTORIAL_BUTTON),
            Field::ResetHints => Control::Button(RESET_HINTS_BUTTON),
            Field::StatisticsStyle => Control::Choice(STYLE),
            Field::StatisticsCorner => Control::Choice(CORNER),
            Field::WindowBorder => Control::Choice(BORDER),
            Field::WindowsTitleBar => Control::Choice(TITLE_BAR),
            Field::ViewerMenuButtonCorner => Control::Choice(CORNER),
            Field::FadeOpacity => Control::Percent {
                min: (GHOSTED_WINDOW_OPACITY_RANGE.0 * 100.0).round() as i32,
                max: (GHOSTED_WINDOW_OPACITY_RANGE.1 * 100.0).round() as i32,
                step: OPACITY_STEP,
            },
            Field::Clipboard
            | Field::Files
            | Field::Notifications
            | Field::LocalInput
            | Field::Statistics
            | Field::Diagnostics
            | Field::TaskbarApps
            | Field::WelcomeAtLaunch => Control::Toggle,
        }
    }

    /// The picture that shows the chosen option under a choice (graphical settings, 2026-11-29). The Mac and the iPad show every
    /// option as a picture to pick; the Windows settings keep the combo box and show the one that is chosen.
    pub fn preview(self) -> Option<Preview> {
        match self {
            Field::Audio => Some(Preview::Thumbnails(&["soundOff", "soundViewedApps", "soundEntireMachine"])),
            Field::CloseButton => Some(Preview::Thumbnails(&["closeStopViewing", "closeOnRemote"])),
            Field::VideoQuality => Some(Preview::Thumbnails(&["qualityStandard", "qualityHigh", "qualityLow"])),
            Field::KeyboardLayout => Some(Preview::Keyboard),
            Field::ModifierMapping => Some(Preview::ModifierKeys),
            Field::FadeOpacity => Some(Preview::FadedWindow),
            Field::StatisticsStyle => Some(Preview::Thumbnails(&["statisticsCompact", "statisticsDetailed"])),
            // The corner pictures show something in a corner of a window: the statistics, or the menu button.
            Field::StatisticsCorner | Field::ViewerMenuButtonCorner => {
                Some(Preview::Thumbnails(&["cornerTopLeading", "cornerTopTrailing", "cornerBottomLeading", "cornerBottomTrailing"]))
            }
            Field::WindowBorder => Some(Preview::Thumbnails(&["borderOff", "borderAccent", "borderServer"])),
            Field::WindowsTitleBar => Some(Preview::Thumbnails(&["titleBarMacAbove", "titleBarWindowsOnly"])),
            _ => None,
        }
    }

    /// Whether the control can be used with these settings: the Mac client only lets diagnostics be turned on while the
    /// detailed statistics are shown.
    pub fn is_enabled(self, settings: &ClientSettings) -> bool {
        match self {
            Field::Diagnostics => settings.shows_statistics && settings.statistics_style == StatisticsStyle::Detailed,
            // Nothing to show again while no hint has been seen (the Apple clients and Android do the same).
            Field::ResetHints => !settings.seen_hints.is_empty(),
            _ => true,
        }
    }

    /// The control's value for these settings.
    pub fn get(self, settings: &ClientSettings) -> i32 {
        let flag = |on: bool| i32::from(on);
        match self {
            Field::Audio => match settings.audio_mode {
                AudioMode::Off => 0,
                AudioMode::ViewedApps => 1,
                AudioMode::EntireMac => 2,
            },
            Field::Clipboard => flag(settings.shares_clipboard),
            Field::Files => flag(settings.transfers_files),
            Field::Notifications => flag(settings.shows_remote_notifications),
            Field::CloseButton => match settings.close_button_action {
                CloseButtonAction::StopViewing => 0,
                CloseButtonAction::CloseRemote => 1,
            },
            Field::VideoQuality => match settings.priority {
                StreamPriority::Smoothness => 0,
                StreamPriority::Sharpness => 1,
                StreamPriority::LowQuality => 2,
            },
            Field::LocalInput => flag(settings.uses_local_input_method),
            Field::KeyboardLayout => match settings.keyboard_layout {
                KeyboardLayout::Automatic => 0,
                KeyboardLayout::Jis => 1,
                KeyboardLayout::Ansi => 2,
                KeyboardLayout::Iso => 3,
            },
            Field::ModifierMapping => match settings.mac_modifier_mapping {
                MacModifierMapping::CtrlIsCommand => 0,
                MacModifierMapping::Physical => 1,
            },
            Field::KeyMapping | Field::IdentifyKeyboard | Field::ShowTutorial | Field::ResetHints => 0,
            Field::ShortcutScope(shortcut) => match settings.shortcut_scope(shortcut) {
                ShortcutScope::Local => 0,
                ShortcutScope::EntireScreen => 1,
                ShortcutScope::Always => 2,
            },
            Field::Statistics => flag(settings.shows_statistics),
            Field::StatisticsStyle => match settings.statistics_style {
                StatisticsStyle::Compact => 0,
                StatisticsStyle::Detailed => 1,
            },
            Field::StatisticsCorner => corner_index(settings.statistics_corner),
            Field::ViewerMenuButtonCorner => corner_index(settings.viewer_menu_button_corner),
            Field::Diagnostics => flag(settings.shows_diagnostics),
            Field::WindowBorder => match settings.window_border {
                WindowBorder::Off => 0,
                WindowBorder::Accent => 1,
                WindowBorder::Server => 2,
            },
            Field::FadeOpacity => (settings.ghosted_window_opacity * 100.0).round() as i32,
            Field::WindowsTitleBar => match settings.windows_title_bar {
                WindowsTitleBar::Standard => 0,
                WindowsTitleBar::RemoteOnly => 1,
            },
            Field::TaskbarApps => flag(settings.shows_remote_apps_in_taskbar),
            Field::WelcomeAtLaunch => flag(settings.shows_welcome_on_launch),
        }
    }

    /// Takes the control's value into the settings; a value the control cannot have leaves them as they are.
    pub fn set(self, settings: &mut ClientSettings, value: i32) {
        let on = value != 0;
        match self {
            Field::Audio => match value {
                0 => settings.audio_mode = AudioMode::Off,
                1 => settings.audio_mode = AudioMode::ViewedApps,
                2 => settings.audio_mode = AudioMode::EntireMac,
                _ => {}
            },
            Field::Clipboard => settings.shares_clipboard = on,
            Field::Files => settings.transfers_files = on,
            Field::Notifications => settings.shows_remote_notifications = on,
            Field::CloseButton => match value {
                0 => settings.close_button_action = CloseButtonAction::StopViewing,
                1 => settings.close_button_action = CloseButtonAction::CloseRemote,
                _ => {}
            },
            Field::VideoQuality => match value {
                0 => settings.priority = StreamPriority::Smoothness,
                1 => settings.priority = StreamPriority::Sharpness,
                2 => settings.priority = StreamPriority::LowQuality,
                _ => {}
            },
            Field::LocalInput => settings.uses_local_input_method = on,
            Field::KeyboardLayout => match value {
                0 => settings.keyboard_layout = KeyboardLayout::Automatic,
                1 => settings.keyboard_layout = KeyboardLayout::Jis,
                2 => settings.keyboard_layout = KeyboardLayout::Ansi,
                3 => settings.keyboard_layout = KeyboardLayout::Iso,
                _ => {}
            },
            Field::ModifierMapping => match value {
                0 => settings.mac_modifier_mapping = MacModifierMapping::CtrlIsCommand,
                1 => settings.mac_modifier_mapping = MacModifierMapping::Physical,
                _ => {}
            },
            Field::KeyMapping | Field::IdentifyKeyboard | Field::ShowTutorial | Field::ResetHints => {}
            Field::ShortcutScope(shortcut) => match value {
                0 => settings.set_shortcut_scope(shortcut, ShortcutScope::Local),
                1 => settings.set_shortcut_scope(shortcut, ShortcutScope::EntireScreen),
                2 => settings.set_shortcut_scope(shortcut, ShortcutScope::Always),
                _ => {}
            },
            Field::Statistics => settings.shows_statistics = on,
            Field::StatisticsStyle => match value {
                0 => settings.statistics_style = StatisticsStyle::Compact,
                1 => settings.statistics_style = StatisticsStyle::Detailed,
                _ => {}
            },
            Field::StatisticsCorner => {
                if let Some(corner) = corner_at(value) { settings.statistics_corner = corner; }
            }
            Field::ViewerMenuButtonCorner => {
                if let Some(corner) = corner_at(value) { settings.viewer_menu_button_corner = corner; }
            }
            Field::Diagnostics => settings.shows_diagnostics = on,
            Field::WindowBorder => match value {
                0 => settings.window_border = WindowBorder::Off,
                1 => settings.window_border = WindowBorder::Accent,
                2 => settings.window_border = WindowBorder::Server,
                _ => {}
            },
            Field::FadeOpacity => {
                let value = self.control().snap(value);
                settings.ghosted_window_opacity = ClientSettings::clamped_ghosted_window_opacity(f64::from(value) / 100.0);
            }
            Field::WindowsTitleBar => match value {
                0 => settings.windows_title_bar = WindowsTitleBar::Standard,
                1 => settings.windows_title_bar = WindowsTitleBar::RemoteOnly,
                _ => {}
            },
            Field::TaskbarApps => settings.shows_remote_apps_in_taskbar = on,
            Field::WelcomeAtLaunch => settings.shows_welcome_on_launch = on,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_field() -> Vec<Field> {
        PAGES.iter().flat_map(|page| items(*page)).map(|item| item.field).collect()
    }

    #[test]
    fn every_field_reads_back_what_it_was_given() {
        for field in every_field() {
            let values: Vec<i32> = match field.control() {
                Control::Toggle => vec![0, 1],
                Control::Choice(choices) => (0..choices.len() as i32).collect(),
                Control::Percent { min, max, .. } => vec![min, 55, max],
                Control::Button(_) => vec![0],
            };
            for value in values {
                let mut settings = ClientSettings::default();
                field.set(&mut settings, value);
                assert_eq!(field.get(&settings), value, "{field:?} = {value}");
            }
        }
    }

    #[test]
    fn a_field_changes_only_its_own_setting() {
        for field in every_field() {
            let mut settings = ClientSettings::default();
            let before = settings.clone();
            let default = field.get(&settings);
            // Setting the value it already has changes nothing.
            field.set(&mut settings, default);
            assert_eq!(settings, before, "{field:?}");
        }
        // One shortcut's choice writes both sets; the other shortcuts and the other fields stay put.
        let mut settings = ClientSettings::default();
        Field::ShortcutScope(SystemShortcut::AppSwitcher).set(&mut settings, 1);
        assert!(!settings.window_shortcuts_sent_to_remote.contains(&SystemShortcut::AppSwitcher));
        assert!(settings.display_shortcuts_sent_to_remote.contains(&SystemShortcut::AppSwitcher));
        Field::ShortcutScope(SystemShortcut::AppSwitcher).set(&mut settings, 2);
        assert!(settings.window_shortcuts_sent_to_remote.contains(&SystemShortcut::AppSwitcher));
        assert!(settings.display_shortcuts_sent_to_remote.contains(&SystemShortcut::AppSwitcher));
        Field::ShortcutScope(SystemShortcut::AppSwitcher).set(&mut settings, 0);
        assert_eq!(settings, ClientSettings::default());
    }

    #[test]
    fn a_choice_the_control_cannot_have_is_ignored() {
        let mut settings = ClientSettings::default();
        let before = settings.clone();
        for field in [
            Field::Audio,
            Field::CloseButton,
            Field::VideoQuality,
            Field::KeyboardLayout,
            Field::ModifierMapping,
            Field::ShortcutScope(SystemShortcut::AppSwitcher),
            Field::StatisticsStyle,
            Field::StatisticsCorner,
            Field::WindowBorder,
            Field::WindowsTitleBar,
            Field::ViewerMenuButtonCorner,
        ] {
            field.set(&mut settings, 99);
            field.set(&mut settings, -1);
        }
        assert_eq!(settings, before);
    }

    #[test]
    fn the_slider_stays_within_what_the_setting_allows() {
        let mut settings = ClientSettings::default();
        Field::FadeOpacity.set(&mut settings, 5);
        assert_eq!(settings.ghosted_window_opacity, GHOSTED_WINDOW_OPACITY_RANGE.0);
        Field::FadeOpacity.set(&mut settings, 100);
        assert_eq!(settings.ghosted_window_opacity, GHOSTED_WINDOW_OPACITY_RANGE.1);
        assert_eq!(Field::FadeOpacity.control(), Control::Percent { min: 20, max: 90, step: 5 });
    }

    #[test]
    fn the_slider_moves_in_steps_of_five_percent_like_the_mac_clients() {
        let control = Field::FadeOpacity.control();
        for (given, expected) in [(20, 20), (22, 20), (23, 25), (47, 45), (48, 50), (88, 90), (90, 90), (0, 20), (200, 90)] {
            assert_eq!(control.snap(given), expected, "{given}");
        }
        let mut settings = ClientSettings::default();
        Field::FadeOpacity.set(&mut settings, 47);
        assert_eq!(Field::FadeOpacity.get(&settings), 45);
        // Only a slider has steps.
        assert_eq!(Control::Toggle.snap(7), 7);
    }

    #[test]
    fn diagnostics_can_be_turned_on_only_while_the_detailed_statistics_are_shown() {
        let mut settings = ClientSettings::default();
        assert!(!Field::Diagnostics.is_enabled(&settings), "compact statistics");
        Field::StatisticsStyle.set(&mut settings, 1);
        assert!(Field::Diagnostics.is_enabled(&settings));
        Field::Statistics.set(&mut settings, 0);
        assert!(!Field::Diagnostics.is_enabled(&settings), "statistics off");
        for field in every_field().into_iter().filter(|field| !matches!(field, Field::Diagnostics | Field::ResetHints)) {
            assert!(field.is_enabled(&settings), "{field:?}");
        }
    }

    #[test]
    fn show_hints_again_is_offered_only_once_a_hint_was_seen() {
        let mut settings = ClientSettings::default();
        assert!(!Field::ResetHints.is_enabled(&settings), "nothing seen");
        settings.seen_hints.push("server.firstShow".into());
        assert!(Field::ResetHints.is_enabled(&settings));
    }

    #[test]
    fn the_defaults_are_what_the_mac_client_starts_with() {
        let settings = ClientSettings::default();
        assert_eq!(Field::Audio.get(&settings), 1, "the apps of the open windows");
        assert_eq!(Field::VideoQuality.get(&settings), 0, "standard");
        assert_eq!(Field::CloseButton.get(&settings), 0, "stop viewing");
        assert_eq!(Field::FadeOpacity.get(&settings), 40);
        assert_eq!(Field::WindowBorder.get(&settings), 0, "off");
        assert_eq!(Field::WindowsTitleBar.get(&settings), 1, "only the remote title bar on new Windows clients");
        for field in [Field::Clipboard, Field::Files, Field::Notifications, Field::Statistics] {
            assert_eq!(field.get(&settings), 1, "{field:?}");
        }
        assert_eq!(Field::LocalInput.get(&settings), 0);
    }

    #[test]
    fn the_pages_are_the_mac_clients_in_the_same_order() {
        assert_eq!(PAGES, [Page::General, Page::Keyboard, Page::GameController, Page::Display, Page::Statistics, Page::Servers, Page::Mcp, Page::Updates, Page::About]);
        let titles: Vec<&str> = PAGES.iter().map(|page| page.title().0).collect();
        assert_eq!(titles, ["General", "Keyboard", "Game Controller", "Display", "Statistics", "Servers", "MCP", "Updates", "About"]);
        // The statistics have a page of their own: the Display page starts with the window border, not with them.
        assert_eq!(items(Page::Statistics).first().map(|item| item.field), Some(Field::Statistics));
        assert_eq!(items(Page::Display).first().map(|item| item.field), Some(Field::WindowBorder));
        assert!(items(Page::Display).iter().all(|item| !matches!(item.field, Field::Statistics | Field::StatisticsStyle | Field::StatisticsCorner | Field::Diagnostics)));
        // The input, keyboard, keys and shortcuts sections start with a heading (the iPad's order; the Mac has no layout).
        let headings: Vec<&str> = items(Page::Keyboard).iter().filter_map(|item| item.header).map(|text| text.0).collect();
        assert_eq!(headings, ["Input", "Keyboard", "Keys", "Shortcuts"]);
        // No other page has one.
        assert!(PAGES.iter().filter(|page| **page != Page::Keyboard).all(|page| items(*page).iter().all(|item| item.header.is_none())));
    }

    #[test]
    fn the_servers_updates_and_about_pages_have_their_words_in_both_languages() {
        use crate::overlay::Language;
        let updates = [CURRENT_VERSION, LAST_CHECKED, NEVER, CHECK_FOR_UPDATES, CHECK_AUTOMATICALLY, UPDATES_NOTE];
        for text in [NO_SAVED_SERVERS, FORGET, SERVERS_NOTE, ABOUT_TAGLINE].into_iter().chain(updates) {
            assert!(text.is_translated(), "{text:?}");
        }
        assert_eq!(about_version(Language::English, "0.9.0", 18), "Version 0.9.0 · Protocol 18");
        assert_eq!(about_version(Language::Japanese, "0.9.0", 18), "バージョン 0.9.0 · プロトコル 18");
    }

    #[test]
    fn every_page_has_its_own_symbol_from_the_icon_font() {
        for (index, page) in PAGES.iter().enumerate() {
            assert!(('\u{E000}'..='\u{F8FF}').contains(&page.glyph()), "{page:?}");
            assert!(PAGES[index + 1..].iter().all(|other| other.glyph() != page.glyph()), "{page:?}");
        }
    }

    #[test]
    fn every_option_with_a_picture_has_one_that_exists() {
        for field in every_field() {
            let Some(preview) = field.preview() else { continue };
            if preview == Preview::FadedWindow {
                assert!(matches!(field.control(), Control::Percent { .. }), "{field:?}: a slider");
                continue;
            }
            let Control::Choice(choices) = field.control() else { panic!("{field:?} has a picture but is not a choice") };
            match preview {
                Preview::FadedWindow => unreachable!(),
                Preview::Thumbnails(names) => {
                    assert_eq!(names.len(), choices.len(), "{field:?}: one picture per option");
                    for name in names {
                        assert!(!crate::settings_thumbnail::shapes(name).is_empty(), "{field:?}: {name}");
                    }
                }
                Preview::ModifierKeys => {
                    assert_eq!(choices.len(), 2);
                    assert_eq!(modifier_mapping_preview(0), [("Ctrl", "Command"), ("Win", "Control")]);
                    assert_eq!(modifier_mapping_preview(1), [("Ctrl", "Control"), ("Win", "Command")]);
                }
                Preview::Keyboard => {
                    assert_eq!(choices.len(), 4, "Automatic, JIS, ANSI, ISO");
                    assert_eq!(keyboard_layout_preview(0), None);
                    assert!((1..4).all(|index| keyboard_layout_preview(index).is_some()));
                }
            }
        }
    }

    #[test]
    fn a_shortcut_row_has_key_caps_and_a_description() {
        for page in PAGES {
            for item in items(page) {
                let Field::ShortcutScope(shortcut) = item.field else { continue };
                assert!(!shortcut_caps(shortcut).is_empty(), "{shortcut:?}");
                for label in [item.label.get(crate::overlay::Language::English), item.label.get(crate::overlay::Language::Japanese)] {
                    let description = shortcut_description(label);
                    assert!(!description.is_empty() && description.len() <= label.len(), "{label}");
                    // The keys are not repeated in the description.
                    assert!(!description.starts_with(shortcut_caps(shortcut)[0]) || shortcut == SystemShortcut::WindowsKey, "{label}");
                }
            }
        }
        assert_eq!(shortcut_description("Ctrl+Space: Switch Input Method"), "Switch Input Method");
        assert_eq!(shortcut_description("Windows Key"), "Windows Key");
    }

    #[test]
    fn the_options_with_a_picture_are_cards_that_fill_the_row() {
        for field in every_field() {
            let Control::Choice(choices) = field.control() else { continue };
            let metrics = card_metrics(field.preview(), choices.len(), 470);
            match field.preview() {
                Some(Preview::Thumbnails(_) | Preview::Keyboard) => {
                    let metrics = metrics.unwrap_or_else(|| panic!("{field:?} has cards"));
                    // Three or more cards and the gaps fill the row (a pixel or two may be left by the division); two are no wider
                    // than one of three and leave the rest of the row empty.
                    let used = metrics.width * choices.len() as i32 + CARD_GAP * (choices.len() as i32 - 1);
                    if choices.len() >= 3 {
                        assert!((470 - used).abs() < choices.len() as i32, "{field:?}: {used}");
                    } else {
                        assert!(used <= 470 && metrics.width == (470 - 2 * CARD_GAP) / 3, "{field:?}: {used}");
                    }
                    assert!(metrics.picture_width > 60 && metrics.picture_height > 10, "{field:?}: {metrics:?}");
                    assert_eq!(metrics.height, metrics.picture_height + 2 * CARD_PADDING + CARD_LABEL_HEIGHT);
                }
                // A key row and a slider's picture stay under their control; a choice with no picture has no cards.
                _ => assert!(metrics.is_none(), "{field:?}"),
            }
        }
        // Four cards (the corners, the layouts) are about 111 wide in a 470 row: a picture of 99 and a height of 61 for a window.
        let four = card_metrics(Some(Preview::Thumbnails(&["a"; 4])), 4, 470).unwrap();
        assert_eq!((four.width, four.picture_width, four.picture_height), (111, 99, 61));
        assert_eq!(card_metrics(None, 3, 470), None);
        assert_eq!(card_metrics(Some(Preview::Keyboard), 0, 470), None);
    }

    #[test]
    fn the_shortcut_legend_has_a_picture_for_each_choice() {
        let Control::Choice(choices) = Field::ShortcutScope(SystemShortcut::InputSource).control() else { panic!("not a choice") };
        let legend = scope_legend();
        assert_eq!(legend.len(), choices.len());
        for ((name, text), choice) in legend.iter().zip(choices) {
            assert!(!crate::settings_thumbnail::shapes(name).is_empty(), "{name}");
            assert_eq!(text, choice);
        }
    }

    #[test]
    fn every_text_is_in_both_languages_and_no_page_repeats_a_field() {
        let fields = every_field();
        for (index, field) in fields.iter().enumerate() {
            assert!(!fields[index + 1..].contains(field), "{field:?} is on two pages");
        }
        for page in PAGES {
            assert!(page.title().is_translated(), "{page:?}");
            for item in items(page) {
                assert!(item.label.is_translated(), "{:?}", item.field);
                for text in [item.header, item.note].into_iter().flatten() {
                    assert!(text.is_translated(), "{:?}", item.field);
                }
                if let Control::Choice(choices) = item.field.control() {
                    assert!(choices.iter().all(|choice| choice.is_translated()), "{:?}", item.field);
                }
            }
        }
    }
}
