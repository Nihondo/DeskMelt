//! `Packages/DeskMeltKit/Tests/Fixtures/stage/stage-menu.json` (P-stage-menu), written by the Swift tests
//! `StageMenuLayoutTests`: the iPad's and Android's "…" menus have the same rows.

use dm_client_core::keys::KeyboardLayout;
use dm_client_core::on_screen_keyboard_layout::Style;
use dm_client_core::stage_menu_layout::{items, AppTouch, Choice, Context, Item};
use serde_json::{json, Value};

fn flag(context: &Value, name: &str) -> bool {
    context[name].as_bool().unwrap()
}

fn choices(value: &Value) -> Vec<Choice> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| Choice { id: choice["id"].as_str().unwrap().to_string(), is_chosen: choice["isChosen"].as_bool().unwrap() })
        .collect()
}

fn context(value: &Value) -> Context {
    Context {
        is_modal_open: flag(value, "isModalOpen"),
        has_window: flag(value, "hasWindow"),
        is_display: flag(value, "isDisplay"),
        is_child: flag(value, "isChild"),
        can_take_picture: flag(value, "canTakePicture"),
        can_send_files: flag(value, "canSendFiles"),
        keeps_remote_size: flag(value, "keepsRemoteSize"),
        is_zoomed_in: flag(value, "isZoomedIn"),
        app_touch: match value["appTouchMode"].as_str() {
            Some("touch") => Some(AppTouch::Touch),
            Some("trackpad") => Some(AppTouch::Trackpad),
            None => None,
            Some(other) => panic!("unknown touch mode {other}"),
        },
        uses_local_input_method: flag(value, "usesLocalInputMethod"),
        can_draw_keyboard: flag(value, "canDrawKeyboard"),
        screen_keyboard_layout: match value["screenKeyboardLayout"].as_str().unwrap() {
            "automatic" => KeyboardLayout::Automatic,
            "jis" => KeyboardLayout::Jis,
            "ansi" => KeyboardLayout::Ansi,
            "iso" => KeyboardLayout::Iso,
            other => panic!("unknown layout {other}"),
        },
        screen_keyboard_style: match value["screenKeyboardStyle"].as_str().unwrap() {
            "mac" => Style::Mac,
            "windows" => Style::Windows,
            other => panic!("unknown style {other}"),
        },
        is_palette_floating: flag(value, "isPaletteFloating"),
        presets: choices(&value["presets"]),
        shows_on_screen_gamepad: flag(value, "showsOnScreenGamepad"),
        can_send_as_controller: flag(value, "canSendAsController"),
        sends_as_controller: flag(value, "sendsAsController"),
        profiles: choices(&value["profiles"]),
        can_split_stage: flag(value, "canSplitStage"),
        is_stage_split: flag(value, "isStageSplit"),
        can_use_picture_in_picture: flag(value, "canUsePictureInPicture"),
        is_controls_only: flag(value, "isControlsOnly"),
        has_widgets: flag(value, "hasWidgets"),
        has_chosen_widgets: flag(value, "hasChosenWidgets"),
    }
}

fn to_json(items: &[Item]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| {
                let mut object = json!({
                    "id": item.id, "isEnabled": item.is_enabled, "isChecked": item.is_checked, "isDestructive": item.is_destructive,
                });
                if let Some(children) = &item.children {
                    object["children"] = to_json(children);
                }
                object
            })
            .collect(),
    )
}

#[test]
fn every_case_of_the_fixture() {
    let fixture: Value = serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/stage-menu.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 7);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        assert_eq!(to_json(&items(&context(&case["context"]))), case["items"], "{name}");
    }
}

#[test]
fn separators_are_named_rows_that_never_act() {
    let all = items(&Context { has_window: true, ..Context::default() });
    let separators: Vec<_> = all.iter().filter(|item| item.is_separator()).collect();
    assert_eq!(separators.len(), 2);
    assert!(separators.iter().all(|item| !item.is_enabled));
}
