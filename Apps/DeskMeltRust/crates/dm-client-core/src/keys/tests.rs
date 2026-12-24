use super::*;

fn key(vk: u16, scan: u16, extended: bool, is_down: bool) -> KeyEvent {
    KeyEvent { vk, scan_code: scan, extended, is_down }
}

// A few keys of a US keyboard, as a low-level hook reports them.
const A: (u16, u16, bool) = (0x41, 0x1E, false);
const C: (u16, u16, bool) = (0x43, 0x2E, false);
const K: (u16, u16, bool) = (0x4B, 0x25, false);
const TAB: (u16, u16, bool) = (VK_TAB, 0x0F, false);
const SPACE: (u16, u16, bool) = (VK_SPACE, 0x39, false);
const ESC: (u16, u16, bool) = (VK_ESCAPE, 0x01, false);
const RETURN: (u16, u16, bool) = (0x0D, 0x1C, false);
const LEFT_ARROW: (u16, u16, bool) = (0x25, 0x4B, true);
const F1: (u16, u16, bool) = (0x70, 0x3B, false);
const LEFT_CTRL: (u16, u16, bool) = (VK_LCONTROL, 0x1D, false);
const LEFT_SHIFT: (u16, u16, bool) = (VK_LSHIFT, 0x2A, false);
const LEFT_ALT: (u16, u16, bool) = (VK_LMENU, 0x38, false);
const LEFT_WIN: (u16, u16, bool) = (VK_LWIN, 0x5B, true);

fn down(keys: (u16, u16, bool)) -> KeyEvent {
    key(keys.0, keys.1, keys.2, true)
}

fn up(keys: (u16, u16, bool)) -> KeyEvent {
    key(keys.0, keys.1, keys.2, false)
}

const COMMAND_LEFT: u64 = flags::COMMAND | flags::DEVICE_LEFT_COMMAND;
const CONTROL_LEFT: u64 = flags::CONTROL | flags::DEVICE_LEFT_CONTROL;

fn router(platform: ServerPlatform, mapping: MacModifierMapping, sent: &[SystemShortcut]) -> KeyRouter {
    KeyRouter::new(platform, mapping, false, KeyPolicy::new(platform, sent.iter().copied().collect()))
}

fn mac_router() -> KeyRouter {
    router(ServerPlatform::MacOs, MacModifierMapping::CtrlIsCommand, &[SystemShortcut::InputSource])
}

fn windows_router(sent: &[SystemShortcut]) -> KeyRouter {
    router(ServerPlatform::Windows, MacModifierMapping::CtrlIsCommand, sent)
}

fn key_event(key_code: u16, is_down: bool, modifiers: u64) -> InputEvent {
    InputEvent::Key { key_code, is_down, is_repeat: false, modifiers }
}

fn mapper(platform: ServerPlatform, jis: bool) -> KeyMapper {
    KeyMapper::new(ModifierScheme::for_server(platform, MacModifierMapping::CtrlIsCommand), jis)
}

// MARK: The table

#[test]
fn every_scan_code_of_the_servers_table_comes_back_as_the_same_mac_key() {
    let mut checked = 0;
    for key_code in 0u16..=0x7F {
        if (0x36..=0x3F).contains(&key_code) {
            continue;
        }
        if let Some(WinKey::Scan { code, extended }) = win_key(key_code, CommandKeyMapping::Control) {
            let class = classify(&key(0, u16::from(code), extended, true), false);
            assert_eq!(class, Class::Key(key_code), "scan {code:#04x} extended {extended}");
            checked += 1;
        }
    }
    // No two Mac keys share a scan code, or one of them would be lost in the inverse table.
    assert_eq!(tables().scan.len(), checked);
    assert_eq!(checked, 89);
}

#[test]
fn letters_and_the_main_block_go_by_position() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    assert_eq!(mapper.process(&down(A)), [key_event(0x00, true, 0)]);
    assert_eq!(mapper.process(&up(A)), [key_event(0x00, false, 0)]);
    // Return, Backspace, Tab, Space, Escape.
    for (keys, mac_key) in [((0x0D, 0x1C, false), 0x24), ((0x08, 0x0E, false), 0x33), (TAB, 0x30), (SPACE, 0x31), (ESC, 0x35)]
    {
        assert_eq!(mapper.process(&down(keys)), [key_event(mac_key, true, 0)]);
        mapper.process(&up(keys));
    }
}

#[test]
fn the_cursor_keys_are_not_the_keypad() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    // Left arrow: E0 4B. The keypad 4 with Num Lock off has the same scan code without E0 (and the same virtual key).
    assert_eq!(mapper.process(&key(0x25, 0x4B, true, true)), [key_event(0x7B, true, 0)]);
    assert_eq!(mapper.process(&key(0x25, 0x4B, false, true)), [key_event(0x56, true, 0)]);
    // Keypad 1 with Num Lock on, and the keypad's own Enter and `/`.
    assert_eq!(mapper.process(&key(0x61, 0x4F, false, true)), [key_event(0x53, true, 0)]);
    assert_eq!(mapper.process(&key(0x0D, 0x1C, true, true)), [key_event(0x4C, true, 0)]);
    assert_eq!(mapper.process(&key(0x6F, 0x35, true, true)), [key_event(0x4B, true, 0)]);
    // Home, Delete and Page Down of the editing block.
    assert_eq!(mapper.process(&key(0x24, 0x47, true, true)), [key_event(0x73, true, 0)]);
    assert_eq!(mapper.process(&key(0x2E, 0x53, true, true)), [key_event(0x75, true, 0)]);
    assert_eq!(mapper.process(&key(0x22, 0x51, true, true)), [key_event(0x79, true, 0)]);
    // Volume keys go by virtual key.
    assert_eq!(mapper.process(&key(0xAF, 0x30, true, true)), [key_event(0x48, true, 0)]);
}

#[test]
fn keys_without_a_mac_counterpart_are_left_alone() {
    let mut router = mac_router();
    // Print Screen (E0 37) and Num Lock.
    for keys in [(0x2C, 0x37, true), (0x90, 0x45, false)] {
        assert_eq!(router.route(down(keys)), Routing { events: Vec::new(), swallow: false });
    }
}

// MARK: Japanese keys

#[test]
fn the_japanese_keys_have_codes_of_their_own() {
    // As Windows reports them with the US layout in force (measured on windows-pc, 2026-11-22): ordinary keys, a scan code each.
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    assert_eq!(mapper.process(&down((0xEB, 0x7B, false))), [key_event(mac::MUHENKAN, true, 0)]);
    assert_eq!(mapper.process(&up((0xEB, 0x7B, false))), [key_event(mac::MUHENKAN, false, 0)]);
    assert_eq!(mapper.process(&down((0xFF, 0x79, false))), [key_event(mac::HENKAN, true, 0)]);
    assert_eq!(mapper.process(&up((0xFF, 0x79, false))), [key_event(mac::HENKAN, false, 0)]);
    assert_eq!(mapper.process(&down((0xFF, 0x70, false))), [key_event(mac::KATAKANA_HIRAGANA, true, 0)]);
    assert_eq!(mapper.process(&up((0xFF, 0x70, false))), [key_event(mac::KATAKANA_HIRAGANA, false, 0)]);
    // With the Japanese layout 変換 and 無変換 are the same ordinary keys, under their own virtual keys.
    assert_eq!(mapper.process(&down((VK_NONCONVERT, 0x7B, false))), [key_event(mac::MUHENKAN, true, 0)]);
    assert_eq!(mapper.process(&up((VK_NONCONVERT, 0x7B, false))), [key_event(mac::MUHENKAN, false, 0)]);
    assert_eq!(mapper.process(&down((VK_CONVERT, 0x79, false))), [key_event(mac::HENKAN, true, 0)]);
    assert_eq!(mapper.process(&up((VK_CONVERT, 0x79, false))), [key_event(mac::HENKAN, false, 0)]);
    // The Japanese ¥, ろ and keypad comma are keys of the Mac JIS layout too.
    assert_eq!(mapper.process(&down((0xDC, 0x7D, false))), [key_event(0x5D, true, 0)]);
    assert_eq!(mapper.process(&down((0xE2, 0x73, false))), [key_event(0x5E, true, 0)]);
}

#[test]
fn the_apple_kana_and_eisu_keys_are_found_by_scan_code_whatever_the_layout() {
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    let pressed = |key_code| [key_event(key_code, true, 0), key_event(key_code, false, 0)];
    // The Japanese layout (measured on windows-pc, 2026-11-24): VK_IME_ON / VK_IME_OFF with the extended scan codes 0xF2 / 0xF1, as
    // ordinary keys.
    assert_eq!(mapper.process(&down((0x16, 0xF2, true))), [key_event(mac::JIS_KANA, true, 0)]);
    assert_eq!(mapper.process(&up((0x16, 0xF2, true))), [key_event(mac::JIS_KANA, false, 0)]);
    assert_eq!(mapper.process(&down((0x1A, 0xF1, true))), [key_event(mac::JIS_EISU, true, 0)]);
    assert_eq!(mapper.process(&up((0x1A, 0xF1, true))), [key_event(mac::JIS_EISU, false, 0)]);
    // With no scan code (an injected key) by virtual key, as before.
    assert_eq!(mapper.process(&down((0x16, 0, false))), [key_event(mac::JIS_KANA, true, 0)]);
    assert_eq!(mapper.process(&down((0x1A, 0, false))), [key_event(mac::JIS_EISU, true, 0)]);
    // The plain scan codes 0x72 / 0x71 are one press each, by scan code whatever the virtual key is. A keyboard that gives a
    // key-down gets one press, and its release is nothing.
    let mut mapper = mapper_new();
    assert_eq!(mapper.process(&down((0xFF, 0x72, false))), pressed(mac::JIS_KANA));
    assert_eq!(mapper.process(&up((0xFF, 0x72, false))), []);
    assert_eq!(mapper.process(&down((0xE9, 0x71, false))), pressed(mac::JIS_EISU));
    assert_eq!(mapper.process(&up((0xE9, 0x71, false))), []);
}

fn mapper_new() -> KeyMapper {
    mapper(ServerPlatform::MacOs, true)
}

#[test]
fn a_push_of_the_apple_kana_and_eisu_keys_that_gives_two_key_ups_is_one_press() {
    // The US layout in force (measured on windows-pc, 2026-11-25, keys.log): no key-down, a key-up when the key goes down and
    // another when it comes up, about 130 ms apart; the virtual key is 0xFF (and 0xE9 for the first 英数 event).
    let mut mapper = mapper_new();
    let pressed = |key_code| [key_event(key_code, true, 0), key_event(key_code, false, 0)];
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    assert_eq!(mapper.process_at(&up((0xFF, 0x72, false)), start), pressed(mac::JIS_KANA));
    assert_eq!(mapper.process_at(&up((0xFF, 0x72, false)), after(134)), []);
    assert_eq!(mapper.process_at(&up((0xE9, 0x71, false)), after(4200)), pressed(mac::JIS_EISU));
    assert_eq!(mapper.process_at(&up((0xFF, 0x71, false)), after(4340)), []);
    // The next push, later than the window, is a press again.
    assert_eq!(mapper.process_at(&up((0xFF, 0x72, false)), after(9000)), pressed(mac::JIS_KANA));
}

#[test]
fn only_the_plain_scan_codes_of_kana_and_eisu_count_a_key_up_as_a_press() {
    // A key-up of the Japanese layout's lock-like keys comes with another key's scan code and is nothing; so is the release of
    // an ordinary key.
    let mut mapper = mapper_new();
    assert_eq!(mapper.process(&up((0xF0, 0x3A, false))), []);
    assert_eq!(mapper.process(&up((0x16, 0xF2, true))), []);
    assert_eq!(mapper.process(&up((0xFF, 0x79, false))), []);
}

#[test]
fn the_key_mapping_screen_takes_a_push_of_kana_and_eisu_that_gives_only_key_ups() {
    let mut capture = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), true);
    let start = Instant::now();
    let first = capture.feed_at(up((0xFF, 0x72, false)), start);
    assert!(matches!(first, Some(Captured::Key(key)) if key.key_code == mac::JIS_KANA), "{first:?}");
    assert_eq!(capture.feed_at(up((0xFF, 0x72, false)), start + Duration::from_millis(134)), None);
}

#[test]
fn the_apple_kana_and_eisu_keys_do_not_settle_that_the_keyboard_is_japanese() {
    // Hangul and Hanja have the same scan codes on a Korean keyboard, so these keys say nothing about the layout.
    let policy = KeyPolicy::new(ServerPlatform::MacOs, KeyPolicy::default_sent_shortcuts());
    let mut router = KeyRouter::new(ServerPlatform::MacOs, MacModifierMapping::default(), false, policy);
    router.route(down((0xFF, 0x72, false)));
    router.route(down((0xE9, 0x71, false)));
    assert!(!router.mapper().layout_is_jis);
}

#[test]
fn an_injected_key_without_a_scan_code_goes_by_virtual_key() {
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    assert_eq!(mapper.process(&down((VK_NONCONVERT, 0, false))), [key_event(mac::MUHENKAN, true, 0)]);
    assert_eq!(mapper.process(&down((VK_CONVERT, 0, false))), [key_event(mac::HENKAN, true, 0)]);
    // The lock-like keys of the Japanese layout are one press each, by virtual key.
    let pressed = |key_code| [key_event(key_code, true, 0), key_event(key_code, false, 0)];
    assert_eq!(mapper.process(&down((VK_OEM_COPY, 0, false))), pressed(mac::KATAKANA_HIRAGANA));
    assert_eq!(mapper.process(&down((VK_OEM_ATTN, 0, false))), pressed(mac::JIS_EISU));
}

#[test]
fn the_virtual_keys_of_half_width_full_width_toggle_whatever_the_layout() {
    // Without a scan code there is no grave accent to mistake them for.
    for vk in [VK_KANJI, VK_OEM_AUTO, VK_OEM_ENLW] {
        let mut mapper = mapper(ServerPlatform::MacOs, false);
        assert_eq!(
            mapper.process(&down((vk, 0, false))),
            [key_event(mac::INPUT_METHOD_TOGGLE, true, 0), key_event(mac::INPUT_METHOD_TOGGLE, false, 0)],
            "{vk:#04X}"
        );
    }
}

#[test]
fn virtual_keys_that_are_other_keys_elsewhere_are_not_taken() {
    // VK_KANA (0x15) is Hangul on a Korean keyboard and does nothing through SendInput; VK_OEM_FINISH (0xF1) is the
    // katakana key, not ひらがな: neither is sent as a key of the Japanese keyboard.
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    for vk in [0x15, 0xF1] {
        assert!(mapper.process(&down((vk, 0, false))).is_empty(), "{vk:#04X}");
    }
}

#[test]
fn half_width_full_width_is_one_press_of_the_toggle_whatever_the_servers_state() {
    // With the US layout in force on a Japanese keyboard: the grave accent's key, with an ordinary release.
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    let toggle = (0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false);
    let pressed = [key_event(mac::INPUT_METHOD_TOGGLE, true, 0), key_event(mac::INPUT_METHOD_TOGGLE, false, 0)];
    let start = Instant::now();
    assert_eq!(mapper.process_at(&down(toggle), start), pressed);
    assert!(mapper.process_at(&up(toggle), start + Duration::from_millis(80)).is_empty());
    // The client keeps no state: each push is the same, and the server flips what it finds.
    assert_eq!(mapper.process_at(&down(toggle), start + Duration::from_millis(3000)), pressed);
    assert!(mapper.process_at(&up(toggle), start + Duration::from_millis(3080)).is_empty());
    assert!(!mapper.is_holding_keys());
}

#[test]
fn a_held_half_width_full_width_is_pressed_once() {
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    let toggle = (0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false);
    let start = Instant::now();
    assert_eq!(mapper.process_at(&down(toggle), start).len(), 2);
    // The first repeat comes after the keyboard's repeat delay, the next ones every 30 ms: none is another press.
    assert!(mapper.process_at(&down(toggle), start + Duration::from_millis(500)).is_empty());
    for step in 1..=30u64 {
        assert!(mapper.process_at(&down(toggle), start + Duration::from_millis(500 + 31 * step)).is_empty());
    }
    assert!(mapper.process_at(&up(toggle), start + Duration::from_millis(1500)).is_empty());
    // A push after that is a new press.
    assert_eq!(mapper.process_at(&down(toggle), start + Duration::from_millis(4000)).len(), 2);
    // Letting go of everything forgets the last push.
    mapper.release_all();
    assert_eq!(mapper.process_at(&down(toggle), start + Duration::from_millis(4100)).len(), 2);
}

/// The Japanese layout, as a low-level hook reported it on windows-pc (2026-11-22, `docs/tests/ime-key-hook-win-20261122-ja`):
/// 半角/全角, ひらがな and 英数 are locks for Windows. The release of one comes only with the next push of one of them, under
/// the scan code of that next key and the virtual key of the first.
#[test]
fn the_lock_like_keys_of_the_japanese_layout_are_one_press_per_push() {
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    let pressed = |key_code| [key_event(key_code, true, 0), key_event(key_code, false, 0)];
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    // 半角/全角: a push is the release of the virtual key it had and the press of the other one, 2 ms apart; nothing at the
    // physical release.
    assert!(mapper.process_at(&up((VK_OEM_AUTO, 0x29, false)), at(0)).is_empty());
    assert_eq!(mapper.process_at(&down((VK_OEM_ENLW, 0x29, false)), at(2)), pressed(mac::INPUT_METHOD_TOGGLE));
    assert!(mapper.process_at(&up((VK_OEM_ENLW, 0x29, false)), at(2400)).is_empty());
    assert_eq!(mapper.process_at(&down((VK_OEM_AUTO, 0x29, false)), at(2402)), pressed(mac::INPUT_METHOD_TOGGLE));
    // Held: a push after the repeat delay and then every 30 ms, each as a release and a press of the other virtual key.
    let mut moment = 4000;
    assert_eq!(mapper.process_at(&down((VK_OEM_ENLW, 0x29, false)), at(moment)), pressed(mac::INPUT_METHOD_TOGGLE));
    for step in 0..14 {
        moment = 4500 + 31 * step;
        let (released, pressed_vk) = if step % 2 == 0 { (VK_OEM_ENLW, VK_OEM_AUTO) } else { (VK_OEM_AUTO, VK_OEM_ENLW) };
        assert!(mapper.process_at(&up((released, 0x29, false)), at(moment)).is_empty());
        assert!(mapper.process_at(&down((pressed_vk, 0x29, false)), at(moment + 1)).is_empty(), "repeat {step}");
    }
    // ひらがな, then 英数: the release of each is under the scan code of the next, and no Caps Lock.
    assert!(mapper.process_at(&up((VK_OEM_ATTN, 0x70, false)), at(10_000)).is_empty());
    assert_eq!(mapper.process_at(&down((VK_OEM_COPY, 0x70, false)), at(10_002)), pressed(mac::KATAKANA_HIRAGANA));
    assert!(mapper.process_at(&down((VK_OEM_COPY, 0x70, false)), at(10_500)).is_empty());
    assert!(mapper.process_at(&down((VK_OEM_COPY, 0x70, false)), at(10_531)).is_empty());
    assert!(mapper.process_at(&up((VK_OEM_COPY, 0x3A, false)), at(14_000)).is_empty());
    assert_eq!(mapper.process_at(&down((VK_OEM_ATTN, 0x3A, false)), at(14_002)), pressed(mac::JIS_EISU));
    // 英数 again, with no release in between: another press.
    assert_eq!(mapper.process_at(&down((VK_OEM_ATTN, 0x3A, false)), at(16_750)), pressed(mac::JIS_EISU));
    assert!(!mapper.is_holding_keys());
}

#[test]
fn a_push_of_each_lock_like_key_is_counted_on_its_own() {
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    let start = Instant::now();
    assert_eq!(mapper.process_at(&down((VK_OEM_COPY, 0x70, false)), start).len(), 2);
    // 英数 right after ひらがな is another key, not a repeat of it.
    assert_eq!(mapper.process_at(&down((VK_OEM_ATTN, 0x3A, false)), start + Duration::from_millis(120)).len(), 2);
    assert_eq!(mapper.process_at(&down((0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false)), start + Duration::from_millis(200)).len(), 2);
}

#[test]
fn on_other_keyboards_that_position_is_the_grave_accent() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    assert_eq!(mapper.process(&down((0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false))), [key_event(0x32, true, 0)]);
}

#[test]
fn keyboard_layouts_name_the_mac_keyboard_types() {
    assert_eq!(KeyboardLayout::Automatic.keyboard_type(), None);
    assert_eq!(KeyboardLayout::Ansi.keyboard_type(), Some(40));
    assert_eq!(KeyboardLayout::Iso.keyboard_type(), Some(41));
    assert_eq!(KeyboardLayout::Jis.keyboard_type(), Some(42));
}

// MARK: Modifiers

#[test]
fn to_a_mac_server_ctrl_is_command_and_win_is_control() {
    let mut router = mac_router();
    assert_eq!(
        router.route(down(LEFT_CTRL)),
        Routing {
            events: vec![InputEvent::FlagsChanged { key_code: mac::COMMAND, modifiers: COMMAND_LEFT }],
            swallow: false
        }
    );
    // Ctrl+C: the key is sent and kept from this PC (it would copy here).
    assert_eq!(router.route(down(C)), Routing { events: vec![key_event(0x08, true, COMMAND_LEFT)], swallow: true });
    assert_eq!(router.route(up(C)), Routing { events: vec![key_event(0x08, false, COMMAND_LEFT)], swallow: true });
    assert_eq!(
        router.route(up(LEFT_CTRL)),
        Routing { events: vec![InputEvent::FlagsChanged { key_code: mac::COMMAND, modifiers: 0 }], swallow: false }
    );
    // The Windows key is ⌃ and is kept from this PC (no Start menu).
    assert_eq!(
        router.route(down(LEFT_WIN)),
        Routing {
            events: vec![InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: CONTROL_LEFT }],
            swallow: true
        }
    );
    // Win+Space is ⌃Space: the input source of the Mac.
    assert_eq!(router.route(down(SPACE)), Routing { events: vec![key_event(0x31, true, CONTROL_LEFT)], swallow: true });
}

#[test]
fn physically_ctrl_is_control_and_win_is_command() {
    let mut router = router(ServerPlatform::MacOs, MacModifierMapping::Physical, &[]);
    assert_eq!(
        router.route(down(LEFT_CTRL)).events,
        [InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: CONTROL_LEFT }]
    );
    router.route(up(LEFT_CTRL));
    let routing = router.route(down(LEFT_WIN));
    assert_eq!(routing.events, [InputEvent::FlagsChanged { key_code: mac::COMMAND, modifiers: COMMAND_LEFT }]);
    assert!(routing.swallow);
    // The right keys are the right ones.
    let right_ctrl = (VK_RCONTROL, 0x1D, true);
    let mut physical = router;
    physical.route(up(LEFT_WIN));
    assert_eq!(
        physical.route(down(right_ctrl)).events,
        [InputEvent::FlagsChanged { key_code: mac::RIGHT_CONTROL, modifiers: flags::CONTROL | flags::DEVICE_RIGHT_CONTROL }]
    );
}

#[test]
fn to_a_windows_server_ctrl_is_control_and_win_is_the_right_command() {
    let mut router = windows_router(&[SystemShortcut::WindowsKey]);
    assert_eq!(
        router.route(down(LEFT_CTRL)).events,
        [InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: CONTROL_LEFT }]
    );
    assert_eq!(router.route(down(C)).events, [key_event(0x08, true, CONTROL_LEFT)]);
    router.route(up(C));
    router.route(up(LEFT_CTRL));
    let right_command = flags::COMMAND | flags::DEVICE_RIGHT_COMMAND;
    for win in [LEFT_WIN, (VK_RWIN, 0x5C, true)] {
        assert_eq!(
            router.route(down(win)),
            Routing {
                events: vec![InputEvent::FlagsChanged { key_code: mac::RIGHT_COMMAND, modifiers: right_command }],
                swallow: true
            }
        );
        router.route(up(win));
    }
}

#[test]
fn shift_and_alt_keep_their_sides() {
    let mut router = mac_router();
    let right_shift = (VK_RSHIFT, 0x36, false);
    let right_alt = (VK_RMENU, 0x38, true);
    assert_eq!(
        router.route(down(LEFT_SHIFT)).events,
        [InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::SHIFT | flags::DEVICE_LEFT_SHIFT }]
    );
    assert_eq!(
        router.route(down(right_shift)).events,
        [InputEvent::FlagsChanged {
            key_code: mac::RIGHT_SHIFT,
            modifiers: flags::SHIFT | flags::DEVICE_LEFT_SHIFT | flags::DEVICE_RIGHT_SHIFT
        }]
    );
    router.route(up(LEFT_SHIFT));
    assert_eq!(
        router.route(down(right_alt)).events,
        [InputEvent::FlagsChanged {
            key_code: mac::RIGHT_OPTION,
            modifiers: flags::SHIFT | flags::DEVICE_RIGHT_SHIFT | flags::OPTION | flags::DEVICE_RIGHT_OPTION
        }]
    );
    // Alt and Shift are sent and also left to this PC (so that Alt+Tab can stay local).
    assert!(!router.route(up(right_alt)).swallow);
}

#[test]
fn a_generic_modifier_code_goes_by_scan_code() {
    let mut mapper = mapper(ServerPlatform::Windows, false);
    assert_eq!(
        mapper.process(&down((VK_SHIFT, 0x36, false))),
        [InputEvent::FlagsChanged { key_code: mac::RIGHT_SHIFT, modifiers: flags::SHIFT | flags::DEVICE_RIGHT_SHIFT }]
    );
    assert_eq!(
        mapper.process(&down((VK_CONTROL, 0x1D, true))),
        [InputEvent::FlagsChanged {
            key_code: mac::RIGHT_CONTROL,
            modifiers: flags::SHIFT | flags::DEVICE_RIGHT_SHIFT | flags::CONTROL | flags::DEVICE_RIGHT_CONTROL
        }]
    );
}

#[test]
fn caps_lock_is_one_event_per_press() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    let caps = (VK_CAPITAL, 0x3A, false);
    assert_eq!(mapper.process(&down(caps)), [InputEvent::FlagsChanged { key_code: mac::CAPS_LOCK, modifiers: flags::CAPS_LOCK }]);
    assert!(mapper.process(&up(caps)).is_empty());
    assert_eq!(mapper.process(&down(A)), [key_event(0x00, true, flags::CAPS_LOCK)]);
    assert_eq!(mapper.process(&down(caps)), [InputEvent::FlagsChanged { key_code: mac::CAPS_LOCK, modifiers: 0 }]);
}

#[test]
fn the_eisu_key_of_a_japanese_keyboard_is_eisu() {
    // With the Japanese layout in force it is VK_OEM_ATTN: one push, whatever the scan code of its release; with another layout
    // the same position is Caps Lock (VK_CAPITAL), as the US-layout log shows.
    let mut mapper = mapper(ServerPlatform::MacOs, true);
    assert_eq!(
        mapper.process(&down((VK_OEM_ATTN, 0x3A, false))),
        [key_event(mac::JIS_EISU, true, 0), key_event(mac::JIS_EISU, false, 0)]
    );
    assert!(mapper.process(&up((VK_OEM_ATTN, 0x70, false))).is_empty());
    assert!(!mapper.is_holding_keys());
}

// MARK: Held keys

#[test]
fn a_held_key_repeats_and_an_unknown_release_is_dropped() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    assert!(mapper.process(&up(A)).is_empty(), "never sent, so never released");
    mapper.process(&down(A));
    assert_eq!(
        mapper.process(&down(A)),
        [InputEvent::Key { key_code: 0x00, is_down: true, is_repeat: true, modifiers: 0 }]
    );
    assert_eq!(mapper.process(&up(A)), [key_event(0x00, false, 0)]);
    assert!(!mapper.is_holding_keys());
}

#[test]
fn a_modifier_that_repeats_changes_nothing() {
    let mut mapper = mapper(ServerPlatform::MacOs, false);
    assert_eq!(mapper.process(&down(LEFT_SHIFT)).len(), 1);
    assert!(mapper.process(&down(LEFT_SHIFT)).is_empty());
    assert!(mapper.process(&up(LEFT_ALT)).is_empty());
}

#[test]
fn release_all_lets_go_of_keys_then_modifiers() {
    let mut router = mac_router();
    router.route(down(LEFT_CTRL));
    router.route(down(LEFT_SHIFT));
    router.route(down(A));
    assert!(router.mapper().is_holding_keys());
    let events = router.release_all();
    let held = COMMAND_LEFT | flags::SHIFT | flags::DEVICE_LEFT_SHIFT;
    // The key first, with everything still held; then the modifiers, the left shift before the left control.
    assert_eq!(
        events,
        [
            key_event(0x00, false, held),
            InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: COMMAND_LEFT },
            InputEvent::FlagsChanged { key_code: mac::COMMAND, modifiers: 0 },
        ]
    );
    assert!(!router.mapper().is_holding_keys());
    assert!(router.release_all().is_empty());
}

// MARK: Policy

fn groups(held: HeldModifiers, vk: u16) -> Option<SystemShortcut> {
    KeyPolicy::shortcut(vk, held)
}

#[test]
fn the_shortcut_groups() {
    let none = HeldModifiers::default();
    let alt = HeldModifiers { alt: true, ..none };
    let alt_shift = HeldModifiers { alt: true, shift: true, ..none };
    let control = HeldModifiers { control: true, ..none };
    let windows = HeldModifiers { windows: true, ..none };
    assert_eq!(groups(alt, VK_TAB), Some(SystemShortcut::AppSwitcher));
    assert_eq!(groups(alt_shift, VK_TAB), Some(SystemShortcut::AppSwitcher));
    assert_eq!(groups(alt, VK_ESCAPE), Some(SystemShortcut::AppSwitcher));
    assert_eq!(groups(control, VK_SPACE), Some(SystemShortcut::InputSource));
    assert_eq!(groups(control, VK_ESCAPE), Some(SystemShortcut::WindowsKey));
    assert_eq!(groups(windows, 0x45), Some(SystemShortcut::WindowsKey));
    assert_eq!(groups(control, 0x43), None, "Ctrl+C belongs to no group");
    assert_eq!(groups(none, VK_TAB), None);
    let reserved = HeldModifiers { control: true, alt: true, shift: true, windows: false };
    assert_eq!(groups(reserved, VK_TAB), None);
    assert!(KeyPolicy::is_reserved(reserved));
}

#[test]
fn alt_tab_stays_here_unless_it_is_sent() {
    let mut router = mac_router();
    assert!(!router.route(down(LEFT_ALT)).swallow, "Alt is sent and also seen here");
    assert_eq!(router.route(down(TAB)), Routing { events: Vec::new(), swallow: false });
    assert_eq!(router.route(up(TAB)), Routing { events: Vec::new(), swallow: false });
    router.route(up(LEFT_ALT));

    let sent = &[SystemShortcut::AppSwitcher];
    let mut router = windows_router(sent);
    router.route(down(LEFT_ALT));
    let option = flags::OPTION | flags::DEVICE_LEFT_OPTION;
    assert_eq!(router.route(down(TAB)), Routing { events: vec![key_event(0x30, true, option)], swallow: true });
    assert_eq!(router.route(up(TAB)), Routing { events: vec![key_event(0x30, false, option)], swallow: true });
}

#[test]
fn the_input_method_shortcut_is_sent_by_default_and_can_be_left_here() {
    let mut router = windows_router(&[SystemShortcut::InputSource]);
    router.route(down(LEFT_CTRL));
    assert_eq!(router.route(down(SPACE)).events, [key_event(0x31, true, CONTROL_LEFT)]);
    let mut local = windows_router(&[]);
    local.route(down(LEFT_CTRL));
    assert_eq!(local.route(down(SPACE)), Routing { events: Vec::new(), swallow: false });
    // Other Ctrl keys are not affected.
    assert_eq!(local.route(down(C)).events, [key_event(0x08, true, CONTROL_LEFT)]);
}

#[test]
fn to_a_windows_server_the_windows_key_stays_here_unless_it_is_sent() {
    let mut router = windows_router(&[SystemShortcut::InputSource]);
    assert_eq!(router.route(down(LEFT_WIN)), Routing { events: Vec::new(), swallow: false });
    // Win+E (the Explorer here): the key is not sent either, because Win is held on this PC.
    assert_eq!(router.route(down((0x45, 0x12, false))), Routing { events: Vec::new(), swallow: false });
    assert_eq!(router.route(up((0x45, 0x12, false))), Routing { events: Vec::new(), swallow: false });
    assert_eq!(router.route(up(LEFT_WIN)), Routing { events: Vec::new(), swallow: false });
    // Ctrl+Esc opens the Start menu here.
    router.route(down(LEFT_CTRL));
    assert_eq!(router.route(down(ESC)), Routing { events: Vec::new(), swallow: false });
}

#[test]
fn to_a_windows_server_the_windows_key_can_be_sent_with_its_shortcuts() {
    let mut router = windows_router(&[SystemShortcut::WindowsKey]);
    assert!(router.route(down(LEFT_WIN)).swallow);
    let routing = router.route(down((0x45, 0x12, false)));
    assert!(routing.swallow);
    assert_eq!(routing.events, [key_event(0x0E, true, flags::COMMAND | flags::DEVICE_RIGHT_COMMAND)]);
    router.route(up((0x45, 0x12, false)));
    assert_eq!(router.route(up(LEFT_WIN)).events.len(), 1);
}

#[test]
fn to_a_mac_server_the_windows_key_always_goes_along() {
    let mut router = router(ServerPlatform::MacOs, MacModifierMapping::Physical, &[]);
    assert!(router.route(down(LEFT_WIN)).swallow);
    let routing = router.route(down(C));
    assert!(routing.swallow);
    assert_eq!(routing.events, [key_event(0x08, true, COMMAND_LEFT)]);
}

#[test]
fn ctrl_alt_shift_with_a_key_is_deskmelts_own() {
    let mut router = mac_router();
    router.route(down(LEFT_CTRL));
    router.route(down(LEFT_ALT));
    router.route(down(LEFT_SHIFT));
    assert_eq!(router.route(down(K)), Routing { events: Vec::new(), swallow: false });
    assert_eq!(router.route(up(K)), Routing { events: Vec::new(), swallow: false });
    // The modifiers themselves were sent, and are released with everything else.
    assert!(router.mapper().is_holding_keys());
}

#[test]
fn a_key_released_after_the_focus_changed_is_left_alone() {
    let mut router = mac_router();
    router.route(down(A));
    assert_eq!(router.release_all(), [key_event(0x00, false, 0)]);
    assert_eq!(router.route(up(A)), Routing { events: Vec::new(), swallow: false });
}

// MARK: Local input method

fn local_router() -> KeyRouter {
    let mut router = mac_router();
    router.set_local_input(true);
    router
}

#[test]
fn local_caps_lock_stays_local_for_both_server_platforms_and_shift() {
    for platform in [ServerPlatform::MacOs, ServerPlatform::Windows] {
        for jis in [false, true] {
            let mut router = KeyRouter::new(platform, MacModifierMapping::default(), jis, KeyPolicy::new(platform, KeyPolicy::default_sent_shortcuts()));
            router.set_local_input(true);
            let caps = (VK_CAPITAL, 0x3A, false);
            for shift in [false, true] {
                if shift { router.route(down(LEFT_SHIFT)); }
                // Toggle on and back off; neither edge may set the remote Caps Lock flag.
                for _ in 0..2 {
                    assert_eq!(router.route(down(caps)), Routing { events: vec![], swallow: false });
                    assert_eq!(router.route(up(caps)), Routing { events: vec![], swallow: false });
                }
                if shift { router.route(up(LEFT_SHIFT)); }
            }
            router.set_local_input(false);
            let remote = router.route(down(caps));
            assert!(remote.swallow);
            assert_eq!(remote.events, [InputEvent::FlagsChanged { key_code: mac::CAPS_LOCK, modifiers: flags::CAPS_LOCK }]);
        }
    }
}

#[test]
fn a_local_caps_lock_release_stays_local_after_changing_modes_or_modifiers() {
    let mut router = local_router();
    let caps = (VK_CAPITAL, 0x3A, false);
    assert!(!router.route(down(caps)).swallow);
    router.set_local_input(false);
    router.route(down(LEFT_CTRL));
    assert_eq!(router.route(up(caps)), Routing { events: vec![], swallow: false });
}

#[test]
fn with_the_local_input_method_the_typing_keys_stay_on_this_pc() {
    let mut router = local_router();
    for keys in [A, SPACE] {
        let pressed = router.route(down(keys));
        assert!(pressed.events.is_empty() && !pressed.swallow, "{keys:?}");
        let released = router.route(up(keys));
        assert!(released.events.is_empty() && !released.swallow, "{keys:?}");
    }
}

#[test]
fn with_the_local_input_method_the_editing_keys_still_go_to_the_server() {
    let mut router = local_router();
    for keys in [TAB, ESC, RETURN, LEFT_ARROW, F1] {
        let pressed = router.route(down(keys));
        assert!(!pressed.events.is_empty() && pressed.swallow, "{keys:?}");
        router.route(up(keys));
    }
}

#[test]
fn with_text_being_composed_the_input_method_gets_every_key() {
    let mut router = local_router();
    router.set_composing(true);
    for keys in [A, TAB, ESC, RETURN, LEFT_ARROW] {
        let pressed = router.route(down(keys));
        assert!(pressed.events.is_empty() && !pressed.swallow, "{keys:?}");
        let released = router.route(up(keys));
        assert!(released.events.is_empty() && !released.swallow, "{keys:?}");
    }
}

#[test]
fn shortcuts_go_to_the_server_even_with_the_local_input_method() {
    let mut router = local_router();
    router.route(down(LEFT_CTRL));
    let pressed = router.route(down(C));
    assert_eq!(pressed.events, [key_event(0x08, true, COMMAND_LEFT)]);
    assert!(pressed.swallow);
    router.route(up(C));
    router.route(up(LEFT_CTRL));
    // Shift only changes what is typed.
    router.route(down(LEFT_SHIFT));
    let typed = router.route(down(A));
    assert!(typed.events.is_empty() && !typed.swallow);
}

#[test]
fn the_japanese_keys_switch_the_local_input_method() {
    let mut router = local_router();
    for keys in [
        (VK_NONCONVERT, 0x7B, false),
        (VK_CONVERT, 0x79, false),
        (VK_OEM_COPY, 0x70, false),
        (VK_KANJI, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false),
    ] {
        let pressed = router.route(down(keys));
        assert!(pressed.events.is_empty() && !pressed.swallow, "{keys:?}");
        let released = router.route(up(keys));
        assert!(released.events.is_empty() && !released.swallow, "{keys:?}");
    }
}

#[test]
fn without_the_local_input_method_nothing_changes() {
    let mut router = mac_router();
    router.set_composing(true);
    let pressed = router.route(down(A));
    assert!(!pressed.events.is_empty() && pressed.swallow);
}

#[test]
fn a_japanese_key_shows_the_keyboard_is_japanese_whatever_windows_says() {
    // `mac_router` was told the layout is not Japanese: the grave accent key is the grave accent.
    let mut router = mac_router();
    let half_full = (0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false);
    assert_eq!(router.route(down(half_full)).events, [key_event(0x32, true, 0)]);
    router.route(up(half_full));
    // 変換 is sent as the key of its own, and from then on the same key position is 半角/全角, in every window of this run.
    let convert = (VK_CONVERT, 0x79, false);
    assert_eq!(router.route(down(convert)).events, [key_event(mac::HENKAN, true, 0)]);
    router.route(up(convert));
    let toggled = router.route(down(half_full));
    assert_eq!(toggled.events, [key_event(mac::INPUT_METHOD_TOGGLE, true, 0), key_event(mac::INPUT_METHOD_TOGGLE, false, 0)]);
    assert!(japanese_keyboard_seen());
}

#[test]
fn ro_and_yen_show_the_keyboard_is_japanese_too() {
    // ろ (scan 0x73) and ¥ (0x7D) are on a Japanese keyboard only: the Brazilian layout, which has a key at the place of ろ, is not
    // supported (decided 2026-11-25), as on the iPad and Android.
    let half_full = (0xC0, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false);
    let toggled = [key_event(mac::INPUT_METHOD_TOGGLE, true, 0), key_event(mac::INPUT_METHOD_TOGGLE, false, 0)];
    // en-US: ろ is VK_ABNT_C1, ¥ has no virtual key; ja-JP: ろ is VK_OEM_102.
    for (name, key) in [("ろ on en-US", (0xC1, 0x73, false)), ("ろ on ja-JP", (0xE2, 0x73, false)), ("¥", (0xFF, 0x7D, false))] {
        let mut router = mac_router();
        assert_eq!(router.route(down(half_full)).events, [key_event(0x32, true, 0)], "{name}: before");
        router.route(up(half_full));
        router.route(down(key));
        router.route(up(key));
        assert_eq!(router.route(down(half_full)).events, toggled, "{name}: after");
    }
    // The key mapping page and Identify Keyboard take the keys the same way.
    let mut capture = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), false);
    capture.feed(down((0xC1, 0x73, false)));
    assert!(matches!(capture.feed(down(half_full)), Some(Captured::Key(key)) if key.key_code == mac::INPUT_METHOD_TOGGLE));
    // The same scan codes with the extended flag are other keys.
    let mut router = mac_router();
    router.route(down((0xC1, 0x73, true)));
    assert!(!router.mapper().layout_is_jis);
}

#[test]
fn a_held_half_width_full_width_reaches_the_server_once_and_stays_off_the_pc() {
    let mut router = KeyRouter::new(
        ServerPlatform::MacOs,
        MacModifierMapping::CtrlIsCommand,
        true,
        KeyPolicy::new(ServerPlatform::MacOs, [SystemShortcut::InputSource].into_iter().collect()),
    );
    let half_full = (VK_KANJI, u16::from(SCAN_HALFWIDTH_FULLWIDTH), false);
    let first = router.route(down(half_full));
    assert_eq!(first.events.len(), 2);
    assert!(first.swallow);
    for _ in 0..2 {
        let repeated = router.route(down(half_full));
        assert!(repeated.events.is_empty() && repeated.swallow, "kept from the PC's own input method");
    }
    let released = router.route(up(half_full));
    assert!(released.events.is_empty() && released.swallow);
    assert!(!router.mapper().is_holding_keys());
}

// MARK: Reserved shortcuts

const D: (u16, u16, bool) = (VK_D, 0x20, false);
const I: (u16, u16, bool) = (VK_I, 0x17, false);
const J: (u16, u16, bool) = (VK_J, 0x24, false);
const S: (u16, u16, bool) = (VK_S, 0x1F, false);
const T: (u16, u16, bool) = (VK_T, 0x14, false);
const W: (u16, u16, bool) = (VK_W, 0x11, false);

#[test]
fn reserved_shortcuts_map_known_keys_and_roundtrip_codes() {
    let cases = [
        (VK_W, ReservedShortcut::StopViewing),
        (VK_C, ReservedShortcut::CopyPicture),
        (VK_S, ReservedShortcut::SavePicture),
        (VK_T, ReservedShortcut::Pin),
        (VK_J, ReservedShortcut::LocalInput),
        (VK_I, ReservedShortcut::ToggleStatistics),
        (VK_D, ReservedShortcut::ShowMenu),
        (VK_G, ReservedShortcut::ShowWidgets),
    ];
    for (vk, expected) in cases {
        assert_eq!(ReservedShortcut::from_vk(vk), Some(expected));
        assert_eq!(ReservedShortcut::from_code(expected as usize), Some(expected));
    }
    assert_eq!(ReservedShortcut::from_vk(0x4B), None);
    assert_eq!(ReservedShortcut::from_code(0), None);
    assert_eq!(ReservedShortcut::from_code(99), None);

    // Top-level Windows popup viewer allows all; Mac/display top-level omits ShowMenu; dialogs allow statistics only.
    assert!(ReservedShortcut::ShowMenu.is_enabled_for(false, true));
    assert!(!ReservedShortcut::ShowMenu.is_enabled_for(false, false));
    assert!(!ReservedShortcut::ShowMenu.is_enabled_for(true, false));
    assert!(ReservedShortcut::StopViewing.is_enabled_for(false, false));
    assert!(!ReservedShortcut::StopViewing.is_enabled_for(true, false));
    assert!(ReservedShortcut::ToggleStatistics.is_enabled_for(true, false));
}

#[test]
fn reserved_shortcuts_fire_once_suppress_repeats_and_swallow_late_release() {
    let all = [
        (W, ReservedShortcut::StopViewing),
        (C, ReservedShortcut::CopyPicture),
        (S, ReservedShortcut::SavePicture),
        (T, ReservedShortcut::Pin),
        (J, ReservedShortcut::LocalInput),
        (I, ReservedShortcut::ToggleStatistics),
        (D, ReservedShortcut::ShowMenu),
    ];
    for (platform, mapping) in [
        (ServerPlatform::Windows, MacModifierMapping::CtrlIsCommand),
        (ServerPlatform::MacOs, MacModifierMapping::CtrlIsCommand),
        (ServerPlatform::MacOs, MacModifierMapping::Physical),
    ] {
        for (keys, expected) in all {
            let mut router = router(platform, mapping, &[]);
            router.route(down(LEFT_CTRL));
            router.route(down(LEFT_ALT));
            router.route(down(LEFT_SHIFT));
            assert_eq!(router.claim_reserved_shortcut(down(keys), |_| true), Some(Some(expected)));
            assert!(router.holds_reserved(keys.0));
            // Auto-repeat stays swallowed and does not fire again.
            assert_eq!(router.claim_reserved_shortcut(down(keys), |_| true), Some(None));
            // Lifting a modifier before releasing the command key still swallows its release without touching remote keys.
            router.route(up(LEFT_SHIFT));
            assert_eq!(router.claim_reserved_shortcut(up(keys), |_| true), Some(None));
            assert!(!router.holds_reserved(keys.0));
            router.route(up(LEFT_ALT));
            router.route(up(LEFT_CTRL));
            assert!(!router.mapper().is_holding_keys());
        }
    }
}

#[test]
fn disabled_and_win_qualified_reserved_shortcuts_do_not_fire() {
    let mut router = mac_router();
    router.route(down(LEFT_CTRL));
    router.route(down(LEFT_ALT));
    router.route(down(LEFT_SHIFT));
    assert_eq!(router.claim_reserved_shortcut(down(D), |s| s != ReservedShortcut::ShowMenu), None);
    assert_eq!(router.claim_reserved_shortcut(up(D), |_| true), None);

    router.route(down(LEFT_WIN));
    assert_eq!(router.claim_reserved_shortcut(down(W), |_| true), None);
    assert_eq!(router.claim_reserved_shortcut(up(W), |_| true), None);
}

#[test]
fn reserved_shortcuts_ignore_unrelated_key_releases_and_work_with_local_ime() {
    // Pre-existing remote key held before Ctrl+Alt+Shift: its release must still reach route().
    let mut remote = mac_router();
    assert!(remote.route(down(W)).swallow);
    remote.route(down(LEFT_CTRL));
    remote.route(down(LEFT_ALT));
    remote.route(down(LEFT_SHIFT));
    assert_eq!(remote.claim_reserved_shortcut(up(W), |_| true), None);
    assert!(remote.route(up(W)).swallow);

    // Toggling Local Input Method works even while IME composition is active.
    let mut router = local_router();
    router.route(down(LEFT_CTRL));
    router.route(down(LEFT_ALT));
    router.route(down(LEFT_SHIFT));
    router.set_composing(true);
    assert_eq!(router.claim_reserved_shortcut(down(J), |_| true), Some(Some(ReservedShortcut::LocalInput)));
    // Focus loss / menu open clears held_reserved so a later key-up isn't treated as held.
    let _ = router.release_all();
    assert_eq!(router.claim_reserved_shortcut(up(J), |_| true), None);
}

#[test]
fn held_key_repeat_after_adding_modifiers_keeps_remote_and_local_routing() {
    for key_tuple in [T, I] {
        let mut router = mac_router();
        assert_eq!(router.claim_reserved_shortcut(down(key_tuple), |_| true), None);
        let initial = router.route(down(key_tuple));
        assert!(initial.swallow);
        assert!(matches!(initial.events.as_slice(), [InputEvent::Key { is_down: true, is_repeat: false, .. }]));

        // Add Ctrl+Alt+Shift while the key is already held.
        router.route(down(LEFT_CTRL));
        router.route(down(LEFT_ALT));
        router.route(down(LEFT_SHIFT));

        // OS auto-repeat must keep flowing to the remote key rather than triggering a reserved shortcut.
        assert_eq!(router.claim_reserved_shortcut(down(key_tuple), |_| true), None);
        let repeat = router.route(down(key_tuple));
        assert!(repeat.swallow);
        assert!(matches!(repeat.events.as_slice(), [InputEvent::Key { is_down: true, is_repeat: true, .. }]));

        // Releasing the key must deliver its remote key-up instead of being swallowed locally.
        assert_eq!(router.claim_reserved_shortcut(up(key_tuple), |_| true), None);
        let release = router.route(up(key_tuple));
        assert!(release.swallow);
        assert!(matches!(release.events.as_slice(), [InputEvent::Key { is_down: false, .. }]));

        router.route(up(LEFT_SHIFT));
        router.route(up(LEFT_ALT));
        router.route(up(LEFT_CTRL));
        assert!(router.release_all().is_empty());

        // Pressing the same key again with modifiers already down still triggers the shortcut cleanly.
        router.route(down(LEFT_CTRL));
        router.route(down(LEFT_ALT));
        router.route(down(LEFT_SHIFT));
        assert!(matches!(router.claim_reserved_shortcut(down(key_tuple), |_| true), Some(Some(_))));
        assert_eq!(router.claim_reserved_shortcut(up(key_tuple), |_| true), Some(None));
        router.route(up(LEFT_SHIFT));
        router.route(up(LEFT_ALT));
        router.route(up(LEFT_CTRL));
    }

    // Even when initial press went to the local IME (not in `mapper`), its repeat must not trigger Pin.
    let mut ime = local_router();
    assert!(!ime.route(down(T)).swallow);
    ime.route(down(LEFT_CTRL));
    ime.route(down(LEFT_ALT));
    ime.route(down(LEFT_SHIFT));
    assert_eq!(ime.claim_reserved_shortcut(down(T), |_| true), None);
    assert_eq!(ime.claim_reserved_shortcut(up(T), |_| true), None);
    assert!(!ime.route(up(T)).swallow);
    ime.route(up(LEFT_SHIFT));
    ime.route(up(LEFT_ALT));
    ime.route(up(LEFT_CTRL));
    assert!(ime.release_all().is_empty());
}

// --- Key remapping (W-87) ---

fn remapping_router(rules: &[(u16, u16)]) -> KeyRouter {
    let mut router = KeyRouter::new(ServerPlatform::Windows, MacModifierMapping::default(), true, KeyPolicy::new(ServerPlatform::Windows, KeyPolicy::default_sent_shortcuts()));
    let rules: Vec<KeyRemapRule> =
        rules.iter().map(|&(from, to)| KeyRemapRule { from, to: crate::key_remap::KeyChord { key_code: to, modifiers: 0 } }).collect();
    router.set_remap_rules(&rules);
    router
}

fn key_events(routing: &Routing) -> Vec<(u16, bool, bool)> {
    routing
        .events
        .iter()
        .map(|event| match event {
            InputEvent::Key { key_code, is_down, is_repeat, .. } => (*key_code, *is_down, *is_repeat),
            other => panic!("not a key: {other:?}"),
        })
        .collect()
}

// A Japanese keyboard's 無変換 (scan 0x7B) and ひらがな (vk 0xF2, a key that is one press, as Windows reports it).
const MUHENKAN: (u16, u16, bool) = (0x1D, 0x7B, false);
const HIRAGANA: (u16, u16, bool) = (0xF2, 0x70, false);

#[test]
fn a_remapped_key_is_sent_as_its_target_with_its_repeats_and_release() {
    let mut router = remapping_router(&[(mac::MUHENKAN, mac::JIS_EISU)]);
    let first = router.route(down(MUHENKAN));
    assert_eq!(key_events(&first), vec![(mac::JIS_EISU, true, false)]);
    assert!(first.swallow, "the PC's own handling of the key is kept from it");
    assert_eq!(key_events(&router.route(down(MUHENKAN))), vec![(mac::JIS_EISU, true, true)], "the hook reports a repeat as another press");
    assert_eq!(key_events(&router.route(up(MUHENKAN))), vec![(mac::JIS_EISU, false, false)]);
}

#[test]
fn a_one_press_key_with_a_rule_is_one_press_and_release_and_its_repeats_are_nothing() {
    // ひらがな (wire 0x103) becomes F13 (0x69).
    let mut router = remapping_router(&[(mac::KATAKANA_HIRAGANA, 0x69)]);
    assert_eq!(key_events(&router.route(down(HIRAGANA))), vec![(0x69, true, false), (0x69, false, false)]);
    assert_eq!(key_events(&router.route(down(HIRAGANA))), vec![], "a push soon after the last is its repeat");
    assert_eq!(key_events(&router.route(up(HIRAGANA))), vec![]);
}

#[test]
fn a_one_press_key_without_a_rule_is_still_the_mappers() {
    let mut router = remapping_router(&[(mac::MUHENKAN, mac::JIS_EISU)]);
    assert_eq!(key_events(&router.route(down(HIRAGANA))), vec![(mac::KATAKANA_HIRAGANA, true, false), (mac::KATAKANA_HIRAGANA, false, false)]);
}

#[test]
fn with_this_pcs_input_method_a_remapped_input_method_key_is_sent_but_a_typing_key_stays_local() {
    // 無変換 is the input method's without a rule; with one it is the server's. A rule for A does not take it from the IME.
    let mut router = remapping_router(&[(mac::MUHENKAN, mac::JIS_EISU), (0x00, 0x7B)]);
    router.set_local_input(true);
    assert_eq!(key_events(&router.route(down(MUHENKAN))), vec![(mac::JIS_EISU, true, false)]);
    router.route(up(MUHENKAN));
    let typed = router.route(down(A));
    assert_eq!(typed, Routing { events: vec![], swallow: false }, "A types through the input method");
}

#[test]
fn a_key_that_goes_to_the_input_method_does_not_hold_the_target_of_a_rule() {
    // R2 (review of 2026-11-24): ← pressed while text is being composed goes to the IME, not to the server; 無変換 → ← then
    // has to send ← down, and its release up.
    let mut router = remapping_router(&[(mac::MUHENKAN, 0x7B)]);
    router.set_local_input(true);
    router.set_composing(true);
    assert_eq!(router.route(down(LEFT_ARROW)), Routing { events: vec![], swallow: false }, "the IME takes the arrow");
    let rule = router.route(down(MUHENKAN));
    assert_eq!(key_events(&rule), vec![(0x7B, true, false)]);
    assert!(rule.swallow);
    assert_eq!(key_events(&router.route(up(MUHENKAN))), vec![(0x7B, false, false)]);
    assert_eq!(router.route(up(LEFT_ARROW)), Routing { events: vec![], swallow: false });
    assert!(router.release_all().is_empty());
}

#[test]
fn a_key_sent_to_the_server_still_holds_the_target_of_a_rule() {
    // Without the IME the arrow is the server's: a rule's key sent on top of it leaves it down, as before.
    let mut router = remapping_router(&[(mac::MUHENKAN, 0x7B)]);
    assert_eq!(router.route(down(LEFT_ARROW)).events.len(), 1);
    assert_eq!(key_events(&router.route(down(MUHENKAN))), vec![]);
    assert_eq!(key_events(&router.route(up(MUHENKAN))), vec![]);
    assert_eq!(router.route(up(LEFT_ARROW)).events.len(), 1);
}

#[test]
fn keys_that_windows_reports_with_the_same_virtual_key_are_not_one_key_for_the_rules() {
    // Review of 2026-11-25: with a US layout 変換 (scan 0x79) and ¥ (scan 0x7D) are both virtual key 0xFF. ¥ is down (no rule),
    // 変換 is pressed over it: that is a new key, and its rule applies, not the "repeat" of ¥.
    const HENKAN: (u16, u16, bool) = (0xFF, 0x79, false);
    const YEN: (u16, u16, bool) = (0xFF, 0x7D, false);
    let mut router = remapping_router(&[(mac::HENKAN, mac::JIS_KANA)]);
    let yen = router.route(down(YEN));
    assert_eq!(yen.events.len(), 1, "¥ is sent as it is");
    assert_eq!(key_events(&router.route(down(HENKAN))), vec![(mac::JIS_KANA, true, false)]);
    assert_eq!(key_events(&router.route(up(HENKAN))), vec![(mac::JIS_KANA, false, false)]);
    assert_eq!(router.route(up(YEN)).events.len(), 1, "¥ lets go of its own key");
    assert!(router.release_all().is_empty());
}

#[test]
fn release_all_lets_go_of_what_a_rule_holds() {
    let mut router = remapping_router(&[(mac::MUHENKAN, mac::JIS_EISU)]);
    router.route(down(MUHENKAN));
    assert_eq!(key_events(&Routing { events: router.release_all(), swallow: false }), vec![(mac::JIS_EISU, false, false)]);
}

// The key mapping screen's capture (W-87 B4).

fn capture(platform: ServerPlatform) -> KeyCapture {
    KeyCapture::new(platform, MacModifierMapping::CtrlIsCommand, false)
}

fn captured_key(key_code: u16, modifiers: u64) -> Option<Captured> {
    Some(Captured::Key(CapturedKey { key_code, modifiers }))
}

#[test]
fn a_key_is_captured_as_the_wire_code_it_is_sent_as() {
    let mut capture = capture(ServerPlatform::MacOs);
    assert_eq!(capture.feed(down(A)), captured_key(0x00, 0));
    // A held key repeats as presses: not a new key. Its release lets it be taken again.
    assert_eq!(capture.feed(down(A)), None);
    assert_eq!(capture.feed(up(A)), None);
    assert_eq!(capture.feed(down(A)), captured_key(0x00, 0));
    assert_eq!(capture.feed(down(LEFT_ARROW)), captured_key(0x7B, 0));
}

#[test]
fn the_modifiers_held_are_those_the_servers_of_the_platform_see() {
    let mut mac = capture(ServerPlatform::MacOs);
    assert_eq!(mac.feed(down(LEFT_CTRL)), None);
    assert_eq!(mac.feed(down(LEFT_SHIFT)), None);
    // A Mac server with Ctrl as ⌘ sees ⇧⌘.
    assert_eq!(mac.feed(down(A)), captured_key(0x00, flags::COMMAND | flags::SHIFT));
    mac.feed(up(A));
    mac.feed(up(LEFT_CTRL));
    assert_eq!(mac.feed(down(A)), captured_key(0x00, flags::SHIFT));

    // A Windows server keeps Ctrl, and its Windows key is the right ⌘.
    let mut windows = capture(ServerPlatform::Windows);
    windows.feed(down(LEFT_CTRL));
    windows.feed(down(LEFT_WIN));
    assert_eq!(windows.feed(down(A)), captured_key(0x00, flags::CONTROL | flags::COMMAND));
}

#[test]
fn caps_lock_and_a_key_without_a_code_cannot_be_used() {
    let mut capture = capture(ServerPlatform::MacOs);
    assert_eq!(capture.feed(down((VK_CAPITAL, 0x3A, false))), Some(Captured::Unmappable));
    assert_eq!(capture.feed(up((VK_CAPITAL, 0x3A, false))), None);
    assert_eq!(capture.feed(down((0xFF, 0x00, false))), Some(Captured::Unmappable));
}

#[test]
fn a_japanese_keys_press_is_one_key_and_its_repeats_are_not() {
    let mut capture = capture(ServerPlatform::MacOs);
    let now = Instant::now();
    // 半角/全角 of the Japanese layout (VK_KANJI): a lock-like key with no release of its own.
    let toggle = (VK_KANJI, 0x29, false);
    assert_eq!(capture.feed_at(down(toggle), now), captured_key(mac::INPUT_METHOD_TOGGLE, 0));
    assert_eq!(capture.feed_at(down(toggle), now + Duration::from_millis(100)), None);
    assert_eq!(capture.feed_at(down(toggle), now + Duration::from_millis(900)), captured_key(mac::INPUT_METHOD_TOGGLE, 0));
}

#[test]
fn a_key_only_a_japanese_keyboard_has_makes_the_grave_accents_position_半角全角() {
    // The grave accent's scan code (0x29) is the grave accent until a key only a Japanese keyboard has comes down.
    let mut capture = capture(ServerPlatform::MacOs);
    let grave = (0xC0, 0x29, false);
    assert_eq!(capture.feed(down(grave)), captured_key(0x32, 0));
    capture.feed(up(grave));
    // 変換 (scan 0x79): the keyboard is Japanese now.
    assert_eq!(capture.feed(down((VK_CONVERT, 0x79, false))), captured_key(mac::HENKAN, 0));
    assert_eq!(capture.feed(down(grave)), captured_key(mac::INPUT_METHOD_TOGGLE, 0));
}

/// What the key mapping screen (and "Identify Keyboard") is given for the keys that tell the layout, on the layouts Windows may
/// have for the keyboard: the wire codes are physical positions, so the layout must not matter.
#[test]
fn the_keys_that_identify_a_keyboard_arrive_as_the_same_wire_codes_on_every_windows_layout() {
    // (name, wire code, virtual key, scan code), each on en-US and then on ja-JP.
    let keys = [
        ("Z", 0x06, 0x5A, 0x2C),
        ("Z (ja-JP)", 0x06, 0x5A, 0x2C),
        // The key next to the left Shift of an ISO keyboard: VK_OEM_102 either way.
        ("the ISO key", 0x0A, 0xE2, 0x56),
        ("the ISO key (ja-JP)", 0x0A, 0xE2, 0x56),
        // ろ is VK_ABNT_C1 on en-US and VK_OEM_102 on ja-JP (the same virtual key as the ISO key, a different scan code).
        ("ろ", 0x5E, 0xC1, 0x73),
        ("ろ (ja-JP)", 0x5E, 0xE2, 0x73),
        ("/", 0x2C, 0xBF, 0x35),
        ("/ (ja-JP)", 0x2C, 0xBF, 0x35),
    ];
    for (name, wire_code, vk, scan) in keys {
        let mut capture = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), false);
        let got = capture.feed(down((vk, scan, false)));
        assert!(matches!(got, Some(Captured::Key(key)) if key.key_code == wire_code), "{name} vk={vk:#X} scan={scan:#X}: {got:?}");
    }
}

/// A place of its own to note that a Japanese-only key was pressed (the process-wide one is shared by every test).
fn own_evidence() -> &'static AtomicBool {
    Box::leak(Box::new(AtomicBool::new(false)))
}

const RO: (u16, u16, bool) = (0xE2, 0x73, false);
const GRAVE: (u16, u16, bool) = (0xC0, 0x29, false);

/// R4 of the review of 2026-11-25: a layout the user chose is not overridden by a key only a Japanese keyboard has (the type told
/// to the server and the key translation come from the same decision).
#[test]
fn a_japanese_only_key_does_not_override_a_layout_the_user_chose() {
    let toggled = [key_event(mac::INPUT_METHOD_TOGGLE, true, 0), key_event(mac::INPUT_METHOD_TOGGLE, false, 0)];
    // Left to the program: ろ settles that the keyboard is Japanese, and the grave accent key is 半角/全角.
    let seen = own_evidence();
    let mut automatic = mac_router().with_evidence(seen);
    automatic.route(down(RO));
    automatic.route(up(RO));
    assert!(seen.load(Ordering::Relaxed));
    assert_eq!(automatic.route(down(GRAVE)).events, toggled);
    // ANSI or ISO was chosen (the router is told not to detect): ろ changes nothing, and neither is noted.
    let seen = own_evidence();
    let mut chosen = mac_router().with_evidence(seen);
    chosen.set_detects_japanese_keyboard(false);
    chosen.route(down(RO));
    chosen.route(up(RO));
    assert!(!seen.load(Ordering::Relaxed));
    assert_eq!(chosen.route(down(GRAVE)).events, [key_event(0x32, true, 0)]);
}

/// R2 of the review of 2026-11-25: the keys pressed to identify a keyboard are no evidence about it, and what a result is saved
/// over is forgotten.
#[test]
fn the_keys_of_identify_keyboard_are_no_evidence_and_a_saved_result_forgets_the_earlier_evidence() {
    let seen = own_evidence();
    let mut capture = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), false).with_evidence(seen);
    capture.set_detects_japanese_keyboard(false);
    // ろ is the key identification asks for on a JIS keyboard: it is given as it is, and nothing is noted.
    assert!(matches!(capture.feed(down(RO)), Some(Captured::Key(key)) if key.key_code == 0x5E));
    assert!(!seen.load(Ordering::Relaxed));
    // The key mapping page does note it (its hint and the grave accent's place follow what the keyboard has shown).
    let mut mapping = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), false).with_evidence(seen);
    mapping.feed(down(RO));
    assert!(seen.load(Ordering::Relaxed));
    // A result is saved: what was seen before it is forgotten (a Japanese-only key pressed afterwards counts again).
    forget_japanese_keyboard_seen_in(seen);
    assert!(!seen.load(Ordering::Relaxed));
}

/// R3 of the review of 2026-11-25: with a layout that is not the Japanese one, a push of the Apple かな / 英数 gives a key-up
/// when the key goes down and another when it comes up. The second is the release however long the push was, not a new press.
#[test]
fn a_push_of_kana_is_one_press_whatever_its_length() {
    let kana_up = || up((0xFF, 0x72, false));
    let pressed = |key_code| [key_event(key_code, true, 0), key_event(key_code, false, 0)];
    let start = Instant::now();
    for hold_ms in [134u64, 699, 750, 2_000, 4_900] {
        let mut mapper = mapper_new();
        assert_eq!(mapper.process_at(&kana_up(), start), pressed(mac::JIS_KANA), "{hold_ms} ms: the push");
        assert_eq!(mapper.process_at(&kana_up(), start + Duration::from_millis(hold_ms)), [], "{hold_ms} ms: the release");
        // The next push, soon after or long after, is a press (a fast second push is not the first one's repeat).
        let next = start + Duration::from_millis(hold_ms + 100);
        assert_eq!(mapper.process_at(&kana_up(), next), pressed(mac::JIS_KANA), "{hold_ms} ms: the next push");
        assert_eq!(mapper.process_at(&kana_up(), next + Duration::from_millis(120)), [], "{hold_ms} ms: its release");
    }
    // A release that never came (a push of one key-up, or a key-up lost with the focus) does not eat the push after the wait.
    let mut mapper = mapper_new();
    assert_eq!(mapper.process_at(&kana_up(), start), pressed(mac::JIS_KANA));
    assert_eq!(mapper.process_at(&kana_up(), start + Duration::from_secs(6)), pressed(mac::JIS_KANA));
    // Letting every key go (the window lost the focus, the connection ended) forgets a release that is waited for.
    let mut mapper = mapper_new();
    assert_eq!(mapper.process_at(&kana_up(), start), pressed(mac::JIS_KANA));
    mapper.release_all();
    assert_eq!(mapper.process_at(&kana_up(), start + Duration::from_millis(300)), pressed(mac::JIS_KANA));
    // 英数 is a key of its own: its push is not the release of かな's.
    let mut mapper = mapper_new();
    assert_eq!(mapper.process_at(&kana_up(), start), pressed(mac::JIS_KANA));
    assert_eq!(mapper.process_at(&up((0xE9, 0x71, false)), start + Duration::from_millis(50)), pressed(mac::JIS_EISU));
}

#[test]
fn the_key_mapping_screen_takes_a_long_push_of_kana_once() {
    let mut capture = KeyCapture::new(ServerPlatform::MacOs, MacModifierMapping::default(), true);
    let start = Instant::now();
    assert!(matches!(capture.feed_at(up((0xFF, 0x72, false)), start), Some(Captured::Key(key)) if key.key_code == mac::JIS_KANA));
    assert_eq!(capture.feed_at(up((0xFF, 0x72, false)), start + Duration::from_millis(1_500)), None);
}

// MARK: Alt with a key (W-118)

#[test]
fn a_key_kept_from_windows_while_alt_is_down_is_noted_until_alt_is_pressed_again() {
    let mut router = mac_router();
    assert!(!router.alt_chord_sent());
    router.route(down(LEFT_ALT));
    assert!(!router.alt_chord_sent(), "Alt alone is not a chord");
    // The key that comes with Alt is the server's alone: Windows sees Alt pressed and let go of with nothing between.
    assert!(router.route(down(A)).swallow);
    assert!(router.alt_chord_sent());
    router.route(up(A));
    router.route(up(LEFT_ALT));
    assert!(router.alt_chord_sent(), "it is asked for after Alt is let go of");
    router.route(down(LEFT_ALT));
    assert!(!router.alt_chord_sent(), "the next Alt press starts again");
    router.route(up(LEFT_ALT));
    assert!(!router.alt_chord_sent(), "Alt alone still opens the menu bar");
}

#[test]
fn an_auto_repeat_of_alt_does_not_forget_the_chord() {
    let mut router = mac_router();
    router.route(down(LEFT_ALT));
    router.route(down(A));
    router.route(down(LEFT_ALT));
    assert!(router.alt_chord_sent());
}

#[test]
fn the_windows_key_kept_from_windows_while_alt_is_down_is_a_chord() {
    // ⌥⌘ begun and given up: Windows sees only Alt pressed and let go of, as with a letter (review 1e3d855..2b84075, R14).
    let mut router = mac_router();
    router.route(down(LEFT_ALT));
    assert!(router.route(down(LEFT_WIN)).swallow);
    assert!(router.alt_chord_sent());
    router.route(up(LEFT_WIN));
    router.route(up(LEFT_ALT));
    assert!(router.alt_chord_sent());
}

#[test]
fn a_modifier_windows_gets_with_alt_is_not_a_chord() {
    let mut router = mac_router();
    router.route(down(LEFT_ALT));
    assert!(!router.route(down(LEFT_CTRL)).swallow);
    assert!(!router.alt_chord_sent());
}

#[test]
fn a_key_windows_gets_with_alt_is_not_a_chord_sent_away() {
    // Alt+Tab is this PC's: Windows sees the key, so it does not take the Alt for one pressed alone.
    let mut router = mac_router();
    router.route(down(LEFT_ALT));
    assert!(!router.route(down(TAB)).swallow);
    assert!(!router.alt_chord_sent());
}

#[test]
fn a_key_with_other_modifiers_but_not_alt_is_not_a_chord() {
    let mut router = mac_router();
    router.route(down(LEFT_CTRL));
    assert!(router.route(down(A)).swallow);
    assert!(!router.alt_chord_sent());
}
