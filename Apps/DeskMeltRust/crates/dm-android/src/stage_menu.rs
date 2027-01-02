//! The stage's "…" menu for Kotlin (G-95): the rows come from `dm_client_core::stage_menu_layout`, the same rule as the
//! iPad's `StageMenuLayout` (P-stage-menu); `StageChrome.kt` gives them their words and pictures by `id`.

use crate::screen_keyboard::ScreenKeyboardStyle;
use crate::settings::{keyboard_layout, KeyLayout};
use dm_client_core::stage_menu_layout::{self as layout, AppTouch, Choice, Context, Item};

/// A preset or a profile in the menu's lists, and whether it is the app's.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StageMenuChoice {
    pub id: String,
    pub is_chosen: bool,
}

/// What the menu depends on, read when it opens (`stage_menu_layout::Context`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StageMenuContext {
    pub is_modal_open: bool,
    pub has_window: bool,
    pub is_display: bool,
    /// The window is a server's child window on a stage of its own (`child_stage`).
    pub is_child: bool,
    pub can_take_picture: bool,
    pub can_send_files: bool,
    pub keeps_remote_size: bool,
    pub is_zoomed_in: bool,
    /// The app's own touch mode: `Some(true)` trackpad, `Some(false)` touch, `None` the default.
    pub app_touch_is_trackpad: Option<bool>,
    pub uses_local_input_method: bool,
    /// The stage has room for the drawn keyboard, so its layout and its keys can be chosen here.
    pub can_draw_keyboard: bool,
    pub screen_keyboard_layout: KeyLayout,
    pub screen_keyboard_style: ScreenKeyboardStyle,
    pub is_palette_floating: bool,
    pub presets: Vec<StageMenuChoice>,
    pub shows_on_screen_gamepad: bool,
    pub can_send_as_controller: bool,
    pub sends_as_controller: bool,
    pub profiles: Vec<StageMenuChoice>,
    /// The stage has room for Handheld Mode, the window above and the controls below (A-75).
    pub can_split_stage: bool,
    pub is_stage_split: bool,
    /// The device can show the window's picture over other apps (A-79).
    pub can_use_picture_in_picture: bool,
    /// This device only works the server and shows no picture (A-76).
    pub is_controls_only: bool,
    /// The window's server offers its desktop widgets (G-102).
    pub has_widgets: bool,
    /// Some of them are chosen: the row shows them; otherwise it asks to choose.
    pub has_chosen_widgets: bool,
}

/// A row of a submenu (the menu is two levels deep).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StageMenuLeaf {
    /// The row's id, `separator:…`, `preset:<id>` or `profile:<id>`.
    pub id: String,
    pub is_separator: bool,
    pub is_enabled: bool,
    pub is_checked: bool,
    pub is_destructive: bool,
}

/// A row of the menu's first level: a row, a separator or a submenu (`is_submenu`, with its `children`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StageMenuRow {
    pub id: String,
    pub is_separator: bool,
    pub is_enabled: bool,
    pub is_checked: bool,
    pub is_destructive: bool,
    pub is_submenu: bool,
    pub children: Vec<StageMenuLeaf>,
}

fn choices(choices: Vec<StageMenuChoice>) -> Vec<Choice> {
    choices.into_iter().map(|choice| Choice { id: choice.id, is_chosen: choice.is_chosen }).collect()
}

fn leaf(item: Item) -> StageMenuLeaf {
    StageMenuLeaf {
        is_separator: item.is_separator(),
        id: item.id,
        is_enabled: item.is_enabled,
        is_checked: item.is_checked,
        is_destructive: item.is_destructive,
    }
}

/// The rows of the menu, in its order.
#[uniffi::export]
pub fn stage_menu_rows(context: StageMenuContext) -> Vec<StageMenuRow> {
    let context = Context {
        is_modal_open: context.is_modal_open,
        has_window: context.has_window,
        is_display: context.is_display,
        is_child: context.is_child,
        can_take_picture: context.can_take_picture,
        can_send_files: context.can_send_files,
        keeps_remote_size: context.keeps_remote_size,
        is_zoomed_in: context.is_zoomed_in,
        app_touch: context.app_touch_is_trackpad.map(|is_trackpad| if is_trackpad { AppTouch::Trackpad } else { AppTouch::Touch }),
        uses_local_input_method: context.uses_local_input_method,
        can_draw_keyboard: context.can_draw_keyboard,
        screen_keyboard_layout: keyboard_layout(context.screen_keyboard_layout),
        screen_keyboard_style: context.screen_keyboard_style.into(),
        is_palette_floating: context.is_palette_floating,
        presets: choices(context.presets),
        shows_on_screen_gamepad: context.shows_on_screen_gamepad,
        can_send_as_controller: context.can_send_as_controller,
        sends_as_controller: context.sends_as_controller,
        profiles: choices(context.profiles),
        can_split_stage: context.can_split_stage,
        is_stage_split: context.is_stage_split,
        can_use_picture_in_picture: context.can_use_picture_in_picture,
        is_controls_only: context.is_controls_only,
        has_widgets: context.has_widgets,
        has_chosen_widgets: context.has_chosen_widgets,
    };
    layout::items(&context)
        .into_iter()
        .map(|item| StageMenuRow {
            is_separator: item.is_separator(),
            is_submenu: item.children.is_some(),
            id: item.id,
            is_enabled: item.is_enabled,
            is_checked: item.is_checked,
            is_destructive: item.is_destructive,
            children: item.children.unwrap_or_default().into_iter().map(leaf).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_is_two_levels_and_keeps_the_layouts_order() {
        let context = StageMenuContext {
            is_modal_open: false,
            has_window: true,
            is_display: false,
            is_child: false,
            can_take_picture: true,
            can_send_files: true,
            keeps_remote_size: false,
            is_zoomed_in: false,
            app_touch_is_trackpad: Some(true),
            uses_local_input_method: false,
            can_draw_keyboard: true,
            screen_keyboard_layout: KeyLayout::Jis,
            screen_keyboard_style: ScreenKeyboardStyle::Mac,
            is_palette_floating: false,
            presets: vec![StageMenuChoice { id: "a".into(), is_chosen: true }],
            shows_on_screen_gamepad: false,
            can_send_as_controller: false,
            sends_as_controller: false,
            profiles: vec![],
            can_split_stage: true,
            is_stage_split: true,
            can_use_picture_in_picture: true,
            is_controls_only: false,
            has_widgets: true,
            has_chosen_widgets: false,
        };
        let rows = stage_menu_rows(context);
        assert!(rows.iter().any(|row| row.id == "chooseWidgets" && row.is_enabled));
        assert!(rows.iter().any(|row| row.id == "controlsOnly" && !row.is_checked));
        assert_eq!(rows[0].id, "windowActions");
        assert_eq!(rows[0].children[0].id, "stopViewing");
        let display = rows.iter().find(|row| row.id == "display").unwrap();
        assert!(display.children.iter().any(|leaf| leaf.id == "splitStage" && leaf.is_checked));
        assert!(display.children.iter().any(|leaf| leaf.id == "pictureInPicture" && leaf.is_enabled));
        let keyboard = rows.iter().find(|row| row.id == "keyboard").unwrap();
        assert!(keyboard.children.iter().any(|leaf| leaf.id == "screenKeyboardJIS" && leaf.is_checked));
        let touch = rows.iter().find(|row| row.id == "touch").unwrap();
        assert!(touch.is_submenu);
        assert!(touch.children.iter().any(|leaf| leaf.id == "touchTrackpad" && leaf.is_checked));
        let palette = rows.iter().find(|row| row.id == "keyPalette").unwrap();
        assert!(palette.children.iter().any(|leaf| leaf.id == "preset:a" && leaf.is_checked));
        assert!(rows.iter().filter(|row| row.is_separator).all(|row| !row.is_submenu));
    }
}
