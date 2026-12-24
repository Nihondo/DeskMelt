//! Settings › Game Controller (W-125), as the Mac's (G-96): the controllers XInput sees, the profiles with their editor,
//! and the key picker of a control. A child of `settings_window`, which draws it with the same parts (cards, buttons,
//! drop-down menus); the profiles are `gamepad`'s library, saved to `key_palette.json`.

use dm_client_core::gamepad_keys::{GamepadProfile, PadBinding, PadControl, PadModifier, PadMouseAction};
use dm_client_core::gamepad_locator;
use dm_client_core::key_palette::{PaletteKey, special_keys};
use dm_client_core::key_palette_picker_selection::{KeyPalettePickerSelection, Kind, Target};
use dm_client_core::localized;
use uuid::Uuid;

use super::*;

const ROW_HEIGHT: f32 = 44.0;
const CONTROL_ROW_HEIGHT: f32 = 48.0;
const LOCATOR_WIDTH: f32 = 56.0;
const CAP_HEIGHT: f32 = 24.0;
const CLEAR_SIZE: f32 = 28.0;
/// Segoe MDL2 Assets' "Cancel" (✕), the clear button beside a control's key.
const CLEAR_GLYPH: &str = "\u{E711}";

thread_local! {
    /// What the key picker shows; set when it opens on a control.
    static PICKER: RefCell<KeyPalettePickerSelection> = RefCell::new(KeyPalettePickerSelection::empty());
}

fn language() -> Language {
    crate::add_server::language()
}

/// A profile's name as the user sees it: a built-in one in the user's language.
fn profile_name(profile: &GamepadProfile) -> String {
    if profile.is_built_in { localized::text(language(), &profile.name, &[]) } else { profile.name.clone() }
}

fn control_name(control: PadControl) -> &'static str {
    localized::tr(language(), control.english_name())
}

/// What a key's cap shows: its symbols, or a mouse action's name in the user's language.
fn cap_text(key: &PaletteKey) -> String {
    match &key.kind {
        PadBinding::Mouse(action) if key.title.as_deref().is_none_or(str::is_empty) => localized::tr(language(), action.english_name()).to_string(),
        _ => key.cap_title(),
    }
}

fn modifier_label(modifier: PadModifier) -> String {
    format!("{}  {}", modifier.symbol(), localized::tr(language(), modifier.english_name()))
}

fn special_name(code: u16) -> String {
    special_keys().into_iter().find(|(known, _)| *known == code).map(|(_, name)| localized::text(language(), &name, &[])).unwrap_or_default()
}

fn target_label(target: Target) -> String {
    match target {
        Target::Character(character) => character.to_uppercase().to_string(),
        Target::Special(code) => special_name(code),
    }
}

fn heading(ctx: &mut PaintCtx, left: f32, y: f32, text: &str) -> f32 {
    ctx.c.text(text, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, 20.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
    y + 24.0
}

/// A note under a card; returns the y below it and the gap.
fn footer(ctx: &mut PaintCtx, left: f32, y: f32, text: &str) -> f32 {
    let height = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, text, CONTENT_WIDTH - 8.0);
    ctx.c.text(text, Rect::new(left + 4.0, y + 6.0, CONTENT_WIDTH - 8.0, height), &ctx.c.formats.note, ctx.c.palette.secondary);
    y + 6.0 + height + SECTION_GAP
}

fn footer_height(write: &IDWriteFactory, formats: &Formats, text: &str) -> f32 {
    6.0 + measure_wrapped_height(write, &formats.note, text, CONTENT_WIDTH - 8.0) + SECTION_GAP
}

fn divider(ctx: &PaintCtx, inner_x: f32, y: f32) {
    ctx.c.line((inner_x, y), (inner_x + SECTION_INNER_WIDTH, y), ctx.c.palette.divider, 1.0);
}

// MARK: The page

const PROFILES_NOTE: &str = "Each control of a game controller or the on-screen game pad is sent as the key chosen for it, held while the control is held. Built-in profiles cannot be changed; duplicate one to make your own.";
const PER_APP_NOTE: &str = "The profile each app uses and whether it gets the pad as a game controller are remembered per app: choose them in the DeskMelt menu › Game Controller while a window of the app is in front.";

fn controllers_card_height(slots: usize) -> f32 {
    if slots == 0 { 46.0 } else { slots as f32 * ROW_HEIGHT }
}

/// The page's height for the window's first size (`measure_page_height`).
pub(super) fn page_height(write: &IDWriteFactory, formats: &Formats) -> f32 {
    let language = language();
    let profiles = crate::gamepad::profiles().len();
    24.0 + controllers_card_height(crate::gamepad::connected_slots().len())
        + SECTION_GAP
        + 24.0
        + (profiles + 1) as f32 * ROW_HEIGHT
        + footer_height(write, formats, localized::tr(language, PROFILES_NOTE))
        + footer_height(write, formats, localized::tr(language, PER_APP_NOTE))
}

pub(super) fn paint_page(ctx: &mut PaintCtx, left: f32, mut y: f32) -> f32 {
    let language = language();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;

    // The controllers XInput sees now (read at each paint).
    y = heading(ctx, left, y, localized::tr(language, "Connected Controllers"));
    let slots = crate::gamepad::connected_slots();
    let card_h = controllers_card_height(slots.len());
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    if slots.is_empty() {
        ctx.c.text(localized::tr(language, "No game controller is connected."), Rect::new(inner_x, y, inner_w, card_h), &ctx.c.formats.body_vcenter, ctx.c.palette.secondary);
    }
    for (row, slot) in slots.iter().enumerate() {
        let row_y = y + row as f32 * ROW_HEIGHT;
        if row > 0 {
            divider(ctx, inner_x, row_y);
        }
        let name = localized::text(language, "Controller {number} (XInput)", &[("number", (slot + 1).to_string())]);
        ctx.c.text(&name, Rect::new(inner_x, row_y, inner_w, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
    }
    y += card_h + SECTION_GAP;

    // The profiles: a row each with Edit…, then New Profile.
    y = heading(ctx, left, y, localized::tr(language, "Profiles"));
    let profiles = crate::gamepad::profiles();
    let card_h = (profiles.len() + 1) as f32 * ROW_HEIGHT;
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    let edit_label = localized::tr(language, "Edit…");
    let edit_w = fit_button_width(ctx, edit_label);
    for (row, profile) in profiles.iter().enumerate() {
        let row_y = y + row as f32 * ROW_HEIGHT;
        if row > 0 {
            divider(ctx, inner_x, row_y);
        }
        ctx.c.text(&profile_name(profile), Rect::new(inner_x, row_y, inner_w - edit_w - 12.0, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
        let button = Rect::new(inner_x + inner_w - edit_w, row_y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0, edit_w, CONTROL_HEIGHT);
        ctx.draw_button(button, edit_label, Action::PadEditProfile(profile.id), true, false);
    }
    let new_y = y + profiles.len() as f32 * ROW_HEIGHT;
    divider(ctx, inner_x, new_y);
    let new_label = localized::tr(language, "New Profile");
    ctx.draw_button(Rect::new(inner_x, new_y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0, fit_button_width(ctx, new_label), CONTROL_HEIGHT), new_label, Action::PadNewProfile, true, false);
    y = footer(ctx, left, y + card_h, localized::tr(language, PROFILES_NOTE));
    footer(ctx, left, y - SECTION_GAP, localized::tr(language, PER_APP_NOTE))
}

// MARK: A profile

pub(super) fn paint_profile(ctx: &mut PaintCtx, left: f32, mut y: f32, id: Uuid) -> f32 {
    let language = language();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let back = pick(settings_form::KEY_MAPPING_BACK);
    ctx.draw_button(Rect::new(left, y, fit_button_width(ctx, back), 28.0), back, Action::PadBack, true, false);
    y += 40.0;
    let Some(profile) = crate::gamepad::profile(id) else { return y };
    let is_mine = !profile.is_built_in;
    y = heading(ctx, left, y, &profile_name(&profile));

    if is_mine {
        paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, ROW_HEIGHT));
        let rename = localized::tr(language, "Rename…");
        let rename_w = fit_button_width(ctx, rename);
        ctx.c.text(localized::tr(language, "Name"), Rect::new(inner_x, y, 120.0, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
        ctx.c.text(&profile.name, Rect::new(inner_x + 120.0, y, inner_w - 120.0 - rename_w - 12.0, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.secondary);
        ctx.draw_button(Rect::new(inner_x + inner_w - rename_w, y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0, rename_w, CONTROL_HEIGHT), rename, Action::PadRename, true, false);
        y += ROW_HEIGHT + SECTION_GAP;
    }

    // The controls: where each is on a controller, its name and its key. A row of the user's profile opens the key's
    // picker, and ✕ beside the key clears it (as the Mac's rows).
    y = heading(ctx, left, y, localized::tr(language, "Controls"));
    let card_h = PadControl::ALL.len() as f32 * CONTROL_ROW_HEIGHT;
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    for (row, control) in PadControl::ALL.into_iter().enumerate() {
        let row_y = y + row as f32 * CONTROL_ROW_HEIGHT;
        let row_rect = Rect::new(left, row_y, CONTENT_WIDTH, CONTROL_ROW_HEIGHT);
        if is_mine {
            let action = Action::PadChooseControl(control);
            if ctx.register(row_rect.inset(1.0), action.clone()) {
                ctx.c.fill_rounded(row_rect.inset(2.0), 6.0, ctx.c.palette.hover);
            }
            if ctx.is_focused(&action) {
                ctx.focus_ring(row_rect.inset(3.0), 6.0);
            }
        }
        if row > 0 {
            divider(ctx, inner_x, row_y);
        }
        let locator_h = dm_win::d2d::thumbnail_height(LOCATOR_WIDTH);
        dm_win::d2d::paint_shapes(&ctx.c, inner_x, row_y + (CONTROL_ROW_HEIGHT - locator_h) / 2.0, LOCATOR_WIDTH, &gamepad_locator::shapes(control.id()));
        let name_x = inner_x + LOCATOR_WIDTH + 12.0;
        ctx.c.text(control_name(control), Rect::new(name_x, row_y, 190.0, CONTROL_ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
        let right = inner_x + inner_w - if is_mine { CLEAR_SIZE + 6.0 } else { 0.0 };
        match profile.key(control) {
            Some(key) => {
                let text = cap_text(&key);
                // Right-aligned up to the control's name: a longer key (a text macro) is cut with an ellipsis.
                let max_width = right - name_x - 190.0;
                let width = dm_win::d2d::cap_width(ctx.c.write, ctx.c.formats, CAP_HEIGHT, &text, Some(40.0)).min(max_width.max(CAP_HEIGHT));
                dm_win::d2d::paint_cap_within(&ctx.c, right - width, row_y + (CONTROL_ROW_HEIGHT - CAP_HEIGHT) / 2.0, CAP_HEIGHT, &text, false, Some(40.0), width);
                if is_mine {
                    let clear = Rect::new(inner_x + inner_w - CLEAR_SIZE, row_y + (CONTROL_ROW_HEIGHT - CLEAR_SIZE) / 2.0, CLEAR_SIZE, CLEAR_SIZE);
                    ctx.draw_icon_button(clear, CLEAR_GLYPH, ctx.c.palette.secondary, Action::PadClearControl(control));
                }
            }
            None => {
                ctx.c.text(localized::tr(language, "None"), Rect::new(name_x + 190.0, row_y, right - name_x - 190.0, CONTROL_ROW_HEIGHT), &ctx.c.formats.body_right_vcenter, ctx.c.palette.secondary);
            }
        }
    }
    y += card_h;
    y = if is_mine { y + SECTION_GAP } else { footer(ctx, left, y, localized::tr(language, "Built-in profiles cannot be changed; duplicate one to make your own.")) };

    let duplicate = localized::tr(language, "Duplicate");
    let mut x = left;
    let duplicate_w = fit_button_width(ctx, duplicate);
    ctx.draw_button(Rect::new(x, y, duplicate_w, CONTROL_HEIGHT), duplicate, Action::PadDuplicate, true, false);
    x += duplicate_w + 10.0;
    if is_mine {
        let delete = localized::tr(language, "Delete Profile");
        ctx.draw_button_destructive(Rect::new(x, y, fit_button_width(ctx, delete), CONTROL_HEIGHT), delete, Action::PadDelete, true);
    }
    y + CONTROL_HEIGHT + SECTION_GAP
}

// MARK: The key picker

/// The choices of the picker's drop-down menu for its kind, with the one chosen now.
fn choices(selection: &KeyPalettePickerSelection) -> (Vec<String>, usize) {
    match selection.kind {
        Kind::Combination => {
            let targets = Target::all();
            let current = targets.iter().position(|target| *target == selection.target).unwrap_or(0);
            (targets.into_iter().map(target_label).collect(), current)
        }
        Kind::Special => {
            let keys = special_keys();
            let current = keys.iter().position(|(code, _)| *code == selection.special).unwrap_or(0);
            (keys.iter().map(|(code, _)| special_name(*code)).collect(), current)
        }
        Kind::Modifier => {
            let current = PadModifier::ALL.iter().position(|modifier| *modifier == selection.modifier).unwrap_or(0);
            (PadModifier::ALL.iter().map(|modifier| modifier_label(*modifier)).collect(), current)
        }
        Kind::Mouse => {
            let current = PadMouseAction::ALL.iter().position(|action| *action == selection.mouse).unwrap_or(0);
            (PadMouseAction::ALL.iter().map(|action| localized::tr(language(), action.english_name()).to_string()).collect(), current)
        }
        Kind::Text => (Vec::new(), 0),
    }
}

fn choose(selection: &mut KeyPalettePickerSelection, index: usize) {
    match selection.kind {
        Kind::Combination => {
            if let Some(target) = Target::all().get(index) {
                selection.target = *target;
            }
        }
        Kind::Special => {
            if let Some((code, _)) = special_keys().get(index) {
                selection.special = *code;
            }
        }
        Kind::Modifier => {
            if let Some(modifier) = PadModifier::ALL.get(index) {
                selection.modifier = *modifier;
            }
        }
        Kind::Mouse => {
            if let Some(action) = PadMouseAction::ALL.get(index) {
                selection.mouse = *action;
            }
        }
        Kind::Text => {}
    }
}

pub(super) fn paint_picker(ctx: &mut PaintCtx, left: f32, mut y: f32, control: PadControl) -> f32 {
    let language = language();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let selection = PICKER.with(|picker| picker.borrow().clone());

    let cancel = pick(settings_form::KEY_MAPPING_CANCEL);
    ctx.draw_button(Rect::new(left, y, fit_button_width(ctx, cancel), 28.0), cancel, Action::PadPickerCancel, true, false);
    y += 40.0;
    y = heading(ctx, left, y, control_name(control));

    // The kind, then what that kind chooses.
    let label_w = 140.0;
    let mut rows = 1.0;
    if selection.kind == Kind::Combination {
        rows += 1.0;
    }
    let card_h = (rows + 1.0) * ROW_HEIGHT;
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    let drop_w = inner_w - label_w;
    let kinds: Vec<String> = Kind::ALL.iter().map(|kind| localized::tr(language, kind.english_name()).to_string()).collect();
    let kind_index = Kind::ALL.iter().position(|kind| *kind == selection.kind).unwrap_or(0);
    ctx.c.text(localized::tr(language, "Kind"), Rect::new(inner_x, y, label_w, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
    ctx.draw_dropdown(Rect::new(inner_x + label_w, y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0, drop_w, CONTROL_HEIGHT), &kinds[kind_index], true, Action::PadKindMenu);
    let mut row_y = y + ROW_HEIGHT;
    if selection.kind == Kind::Combination {
        divider(ctx, inner_x, row_y);
        let box_w = inner_w / 4.0;
        for (index, modifier) in PadModifier::ALL.into_iter().enumerate() {
            let rect = Rect::new(inner_x + index as f32 * box_w, row_y + (ROW_HEIGHT - 26.0) / 2.0, box_w - 4.0, 26.0);
            let checked = selection.modifiers & modifier.mask() != 0;
            ctx.draw_checkbox(rect, &modifier_label(modifier), checked, true, Action::PadPickerModifier(index));
        }
        row_y += ROW_HEIGHT;
    }
    divider(ctx, inner_x, row_y);
    let control_y = row_y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0;
    match selection.kind {
        Kind::Text => {
            let enter = localized::tr(language, "Enter Text…");
            let enter_w = fit_button_width(ctx, enter);
            let (shown, color) = if selection.text.is_empty() {
                (localized::tr(language, "Text to Send").to_string(), ctx.c.palette.secondary)
            } else {
                (selection.text.clone(), ctx.c.palette.text)
            };
            ctx.c.text(&shown, Rect::new(inner_x, row_y, inner_w - enter_w - 12.0, ROW_HEIGHT), &ctx.c.formats.body_vcenter, color);
            ctx.draw_button(Rect::new(inner_x + inner_w - enter_w, control_y, enter_w, CONTROL_HEIGHT), enter, Action::PadEnterText, true, false);
        }
        _ => {
            let label = if selection.kind == Kind::Combination { localized::tr(language, "Key") } else { localized::tr(language, selection.kind.english_name()) };
            let (items, current) = choices(&selection);
            ctx.c.text(label, Rect::new(inner_x, row_y, label_w, ROW_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
            ctx.draw_dropdown(Rect::new(inner_x + label_w, control_y, drop_w, CONTROL_HEIGHT), items.get(current).map_or("", String::as_str), true, Action::PadPickerChoice);
        }
    }
    y += card_h;
    y = if selection.kind == Kind::Mouse {
        footer(ctx, left, y, localized::tr(language, "Clicks and the wheel act where the pointer last was in the window, or in its middle."))
    } else {
        y + SECTION_GAP
    };

    // The label shown on the key instead of its symbols.
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, ROW_HEIGHT));
    let change = localized::tr(language, "Change…");
    let change_w = fit_button_width(ctx, change);
    let (shown, color) = if selection.title.trim().is_empty() {
        (localized::tr(language, "Label (Optional)").to_string(), ctx.c.palette.secondary)
    } else {
        (selection.title.clone(), ctx.c.palette.text)
    };
    ctx.c.text(&shown, Rect::new(inner_x, y, inner_w - change_w - 12.0, ROW_HEIGHT), &ctx.c.formats.body_vcenter, color);
    ctx.draw_button(Rect::new(inner_x + inner_w - change_w, y + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0, change_w, CONTROL_HEIGHT), change, Action::PadPickerTitle, true, false);
    y = footer(ctx, left, y + ROW_HEIGHT, localized::tr(language, "Shown on the key instead of its symbols."));

    // The key it makes, and the button that gives it to the control.
    let key = selection.key();
    let use_label = pick(settings_form::KEY_MAPPING_USE_KEY);
    let use_w = fit_button_width(ctx, use_label);
    ctx.draw_button(Rect::new(left, y, use_w, CONTROL_HEIGHT), use_label, Action::PadPickerUse, key.is_some(), true);
    if let Some(key) = key {
        let cap_x = left + use_w + 14.0;
        dm_win::d2d::paint_cap_within(&ctx.c, cap_x, y + (CONTROL_HEIGHT - CAP_HEIGHT) / 2.0, CAP_HEIGHT, &cap_text(&key), true, Some(40.0), left + CONTENT_WIDTH - cap_x);
    }
    y + CONTROL_HEIGHT + SECTION_GAP
}

// MARK: Actions

fn window() -> Option<HWND> {
    WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.hwnd))
}

fn open(extra: ExtraPage) {
    EXTRA.with(|page| page.set(extra));
    if let Some(index) = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.page_list.len())) {
        select_page(index);
    }
}

fn back_to_page() {
    let page = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|state| state.page_list.iter().position(|page| *page == Page::GameController)));
    if let Some(page) = page {
        select_page(page);
    }
}

/// The profile the open sub-page shows.
fn open_profile() -> Option<Uuid> {
    match EXTRA.with(Cell::get) {
        ExtraPage::PadProfile(id) | ExtraPage::PadKey(id, _) => Some(id),
        _ => None,
    }
}

fn ask_text(title: &str, initial: &str) -> Option<String> {
    let owner = window()?;
    let language = language();
    crate::text_prompt::ask(owner, title, title, initial, localized::tr(language, "OK"), localized::tr(language, "Cancel"))
}

/// The drop-down menu of `action` under its control; the index picked.
fn menu(action: &Action, anchor: Option<Rect>, items: &[String], current: usize) -> Option<usize> {
    let (hwnd, scale, rect) = WINDOW.with(|slot| {
        let slot = slot.borrow();
        let state = slot.as_ref()?;
        let rect = anchor.or_else(|| state.focus_items.iter().find(|(_, a)| a == action).map(|(r, _)| *r))?;
        Some((state.hwnd, state.scale, rect))
    })?;
    show_dropdown_menu(hwnd, scale, rect, items, current, action.clone())
}

fn refresh() {
    if let Some(hwnd) = window() {
        invalidate(hwnd);
    }
}

pub(super) fn act(action: Action, anchor: Option<Rect>) {
    let language = language();
    match action {
        Action::PadEditProfile(id) => open(ExtraPage::PadProfile(id)),
        Action::PadNewProfile => {
            let copy = crate::gamepad::change_library(|library| library.duplicate_gamepad_profile(GamepadProfile::ARROW_KEYS_ID, localized::tr(language, "New Profile")));
            if let Some(copy) = copy {
                open(ExtraPage::PadProfile(copy.id));
            }
        }
        Action::PadBack => back_to_page(),
        Action::PadRename => {
            let Some(profile) = open_profile().and_then(crate::gamepad::profile) else { return };
            if let Some(name) = ask_text(localized::tr(language, "Name"), &profile.name) {
                let name = name.trim();
                if !name.is_empty() {
                    let renamed = GamepadProfile { name: name.to_string(), ..profile };
                    crate::gamepad::change_library(|library| library.update_gamepad_profile(renamed));
                }
            }
            refresh();
        }
        Action::PadDuplicate => {
            let Some(profile) = open_profile().and_then(crate::gamepad::profile) else { return };
            let name = localized::text(language, "Copy of {name}", &[("name", profile_name(&profile))]);
            // The copy opens, so that the user sees it and can change it at once.
            if let Some(copy) = crate::gamepad::change_library(|library| library.duplicate_gamepad_profile(profile.id, &name)) {
                open(ExtraPage::PadProfile(copy.id));
            }
        }
        Action::PadDelete => {
            if let Some(id) = open_profile() {
                crate::gamepad::change_library(|library| library.delete_gamepad_profile(id));
            }
            back_to_page();
        }
        Action::PadChooseControl(control) => {
            let Some(id) = open_profile() else { return };
            let key = crate::gamepad::profile(id).and_then(|profile| profile.key(control));
            PICKER.with(|picker| *picker.borrow_mut() = KeyPalettePickerSelection::new(key.as_ref()));
            open(ExtraPage::PadKey(id, control));
        }
        Action::PadClearControl(control) => {
            if let Some(id) = open_profile() {
                crate::gamepad::change_library(|library| library.bind_gamepad_control(id, control, None));
            }
            refresh();
        }
        Action::PadPickerCancel => {
            if let Some(id) = open_profile() {
                open(ExtraPage::PadProfile(id));
            }
        }
        Action::PadKindMenu => {
            let kinds: Vec<String> = Kind::ALL.iter().map(|kind| localized::tr(language, kind.english_name()).to_string()).collect();
            let current = PICKER.with(|picker| Kind::ALL.iter().position(|kind| *kind == picker.borrow().kind).unwrap_or(0));
            if let Some(index) = menu(&action, anchor, &kinds, current) {
                PICKER.with(|picker| picker.borrow_mut().kind = Kind::ALL[index]);
                refresh();
            }
        }
        Action::PadPickerModifier(index) => {
            if let Some(modifier) = PadModifier::ALL.get(index) {
                PICKER.with(|picker| picker.borrow_mut().modifiers ^= modifier.mask());
                refresh();
            }
        }
        Action::PadPickerChoice => {
            let (items, current) = PICKER.with(|picker| choices(&picker.borrow()));
            if let Some(index) = menu(&action, anchor, &items, current) {
                PICKER.with(|picker| choose(&mut picker.borrow_mut(), index));
                refresh();
            }
        }
        Action::PadEnterText => {
            let initial = PICKER.with(|picker| picker.borrow().text.clone());
            if let Some(text) = ask_text(localized::tr(language, "Text to Send"), &initial) {
                PICKER.with(|picker| picker.borrow_mut().text = text);
            }
            refresh();
        }
        Action::PadPickerTitle => {
            let initial = PICKER.with(|picker| picker.borrow().title.clone());
            if let Some(title) = ask_text(localized::tr(language, "Label (Optional)"), &initial) {
                PICKER.with(|picker| picker.borrow_mut().title = title);
            }
            refresh();
        }
        Action::PadPickerUse => {
            let ExtraPage::PadKey(id, control) = EXTRA.with(Cell::get) else { return };
            let Some(key) = PICKER.with(|picker| picker.borrow().key()) else { return };
            crate::gamepad::change_library(|library| library.bind_gamepad_control(id, control, Some(key)));
            open(ExtraPage::PadProfile(id));
        }
        _ => {}
    }
}
