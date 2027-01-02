//! The stage's "…" menu of the iPad / iPhone and Android (G-95, the first part of A-62): which rows it has, in which
//! order and submenus, and which are enabled and checked. Each client gives the rows their words and pictures by `id`
//! and does what they ask. The Swift side is `DMClient/StageMenuLayout.swift`; both are checked against
//! `Packages/DeskMeltKit/Tests/Fixtures/stage/stage-menu.json`.
//!
//! The top level holds what acts on the window, how it is shown and the toolbar, one row per topic of the input in the order
//! of the settings pages (keyboard, touch, key palette, game controller) with Headless Mode after them, then the server's
//! widgets (only when it offers them), the servers, the settings and the help (G-121).

use crate::keys::KeyboardLayout;
use crate::on_screen_keyboard_layout::Style;

/// How a finger points at the app's windows, when the app has a mode of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppTouch {
    Touch,
    Trackpad,
}

/// A preset or a profile in a list, and whether it is the app's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub is_chosen: bool,
}

/// What the menu depends on, read when it opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// A sheet or the file picker is up: nothing in the menu acts.
    pub is_modal_open: bool,
    /// The menu has a window on the stage to act on.
    pub has_window: bool,
    /// The window is an entire screen (no size of its own, nothing to minimize or close).
    pub is_display: bool,
    /// The window is a server's child window on a stage of its own (`child_stage`): it keeps its size and cannot be
    /// minimized, but can be closed there.
    pub is_child: bool,
    pub can_take_picture: bool,
    pub can_send_files: bool,
    pub keeps_remote_size: bool,
    pub is_zoomed_in: bool,
    /// The app's own touch mode; `None` follows the default.
    pub app_touch: Option<AppTouch>,
    pub uses_local_input_method: bool,
    /// The stage has room for the drawn keyboard, so its layout and its keys can be chosen here.
    pub can_draw_keyboard: bool,
    pub screen_keyboard_layout: KeyboardLayout,
    pub screen_keyboard_style: Style,
    pub is_palette_floating: bool,
    pub presets: Vec<Choice>,
    pub shows_on_screen_gamepad: bool,
    /// The window's server can show a virtual game controller.
    pub can_send_as_controller: bool,
    pub sends_as_controller: bool,
    pub profiles: Vec<Choice>,
    /// The stage has room for Handheld Mode, the window above and the controls below (I-71 / A-75).
    pub can_split_stage: bool,
    /// It is in two halves, as the user asked or as its fold decides: the buttons and the key palette have their place there.
    pub is_stage_split: bool,
    /// The device can show the window's picture over other apps (Picture in Picture, G-119).
    pub can_use_picture_in_picture: bool,
    /// The stage has the controls and no picture (Headless Mode, G-118): the rows about the picture and about where the
    /// controls are have nothing to act on.
    pub is_controls_only: bool,
    /// The window's server offers its desktop widgets (G-102).
    pub has_widgets: bool,
    /// Some of that server's widgets are chosen: the row shows them; otherwise it asks to choose.
    pub has_chosen_widgets: bool,
}

/// A row, a separator (`separator:` and a name) or a list entry (`preset:` / `profile:` and the choice's id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub is_enabled: bool,
    pub is_checked: bool,
    pub is_destructive: bool,
    /// A submenu's rows; `None` for a row.
    pub children: Option<Vec<Item>>,
}

pub const SEPARATOR_PREFIX: &str = "separator:";
pub const PRESET_PREFIX: &str = "preset:";
pub const PROFILE_PREFIX: &str = "profile:";

impl Item {
    pub fn is_separator(&self) -> bool {
        self.id.starts_with(SEPARATOR_PREFIX)
    }

    fn row(id: &str, is_enabled: bool) -> Self {
        Self { id: id.to_string(), is_enabled, is_checked: false, is_destructive: false, children: None }
    }

    fn checked(id: &str, is_enabled: bool, is_checked: bool) -> Self {
        Self { is_checked, ..Self::row(id, is_enabled) }
    }

    fn submenu(id: &str, is_enabled: bool, children: Vec<Item>) -> Self {
        Self { children: Some(children), ..Self::row(id, is_enabled) }
    }

    fn separator(name: &str) -> Self {
        Self::row(&format!("{SEPARATOR_PREFIX}{name}"), false)
    }
}

// parity: P-stage-menu
/// The menu's rows (`DMClient.StageMenuLayout.items`).
pub fn items(context: &Context) -> Vec<Item> {
    let enabled = !context.is_modal_open && context.has_window;
    let free = !context.is_modal_open;

    let mut window = Vec::new();
    if !context.is_controls_only {
        window.extend([Item::row("stopViewing", enabled), Item::separator("stopViewing")]);
    }
    window.extend([
        Item::row("picture", enabled && context.can_take_picture),
        Item::row("sendFiles", enabled && context.can_send_files),
    ]);
    if !context.is_display {
        window.push(Item::separator("remote"));
        if !context.is_child && !context.is_controls_only {
            window.push(Item::row("minimizeRemote", enabled));
        }
        window.push(Item { is_destructive: true, ..Item::row("closeRemote", enabled) });
    }

    let mut display = Vec::new();
    if !context.is_display && !context.is_child {
        display.push(Item::checked("keepSize", enabled, context.keeps_remote_size));
    }
    display.push(Item::row("showWholeWindow", enabled && context.is_zoomed_in));
    if context.can_split_stage || context.can_use_picture_in_picture {
        display.push(Item::separator("modes"));
    }
    if context.can_split_stage {
        display.push(Item::checked("splitStage", enabled, context.is_stage_split));
    }
    if context.can_use_picture_in_picture {
        display.push(Item::row("pictureInPicture", enabled));
    }

    let mut keyboard = vec![Item::checked("localInput", enabled, context.uses_local_input_method)];
    if context.can_draw_keyboard {
        keyboard.push(Item::separator("screenKeyboardLayout"));
        keyboard.extend(
            [
                ("screenKeyboardAutomatic", KeyboardLayout::Automatic),
                ("screenKeyboardJIS", KeyboardLayout::Jis),
                ("screenKeyboardANSI", KeyboardLayout::Ansi),
                ("screenKeyboardISO", KeyboardLayout::Iso),
            ]
            .map(|(id, layout)| Item::checked(id, enabled, context.screen_keyboard_layout == layout)),
        );
        keyboard.push(Item::separator("screenKeyboardStyle"));
        keyboard.extend(
            [("screenKeyboardMac", Style::Mac), ("screenKeyboardWindows", Style::Windows)]
                .map(|(id, style)| Item::checked(id, enabled, context.screen_keyboard_style == style)),
        );
    }

    let touch = vec![
        Item::checked("touchOneFinger", enabled, context.app_touch == Some(AppTouch::Touch)),
        Item::checked("touchTrackpad", enabled, context.app_touch == Some(AppTouch::Trackpad)),
        Item::separator("touchDefault"),
        Item::checked("touchDefault", enabled, context.app_touch.is_none()),
    ];

    let mut palette = Vec::new();
    // In the lower half the key palette has its place: nothing floats.
    if !context.is_controls_only && !context.is_stage_split {
        palette.push(Item::checked("floatKeyPalette", enabled, context.is_palette_floating));
        palette.push(Item::separator("presets"));
    }
    palette.extend(context.presets.iter().map(|preset| Item::checked(&format!("{PRESET_PREFIX}{}", preset.id), enabled, preset.is_chosen)));
    palette.push(Item::separator("managePresets"));
    palette.push(Item::row("managePresets", free));

    let mut gamepad = vec![
        Item::checked("showOnScreenGamepad", enabled, context.shows_on_screen_gamepad),
        Item::checked(
            "sendAsController",
            enabled && context.can_send_as_controller,
            context.can_send_as_controller && context.sends_as_controller,
        ),
        Item::separator("profiles"),
    ];
    gamepad.extend(context.profiles.iter().map(|profile| Item::checked(&format!("{PROFILE_PREFIX}{}", profile.id), enabled, profile.is_chosen)));

    let mut rows = vec![Item::submenu("windowActions", enabled, window)];
    if !context.is_controls_only {
        rows.push(Item::submenu("display", enabled, display));
        // The lower half's bar cannot be hidden.
        if !context.is_stage_split {
            rows.push(Item::row("toolbar", enabled));
        }
    }
    rows.extend([Item::separator("topics"), Item::submenu("keyboard", enabled, keyboard)]);
    if !context.is_controls_only {
        rows.push(Item::submenu("touch", enabled, touch));
    }
    rows.extend([
        Item::submenu("keyPalette", enabled, palette),
        Item::submenu("gameController", enabled, gamepad),
        Item::checked("controlsOnly", enabled, context.is_controls_only),
        Item::separator("navigation"),
    ]);
    if context.has_widgets {
        rows.push(Item::row(if context.has_chosen_widgets { "widgets" } else { "chooseWidgets" }, enabled));
    }
    rows.extend([
        Item::row("servers", free),
        Item::row("settings", free),
        Item::submenu("help", free, vec![Item::row("shortcuts", free), Item::row("tutorial", free)]),
    ]);
    rows
}
