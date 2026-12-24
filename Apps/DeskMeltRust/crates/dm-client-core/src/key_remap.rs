//! Key remapping (G-64 / A-44 / W-87 / I-44, the plan in `docs/plan/local-ime-key-remap-20261122.md`): the user turns a key of
//! the physical keyboard into another key, or a key with modifiers, for the servers of one platform (Mac servers and Windows
//! servers have a set of their own: a Mac's かな key is 変換 for a Windows server, say).
//!
//! A rule is `from → to`, in the wire's key codes (Mac virtual key codes, and DeskMelt's 0x100–0x103 for the JIS keys a Mac
//! has none for), which every client's own table produces from its physical keys: one rule means the same on all four
//! clients, and the same JSON is read by Swift (`DMInput/KeyRemap.swift`, which runs the same cases:
//! `Packages/DeskMeltKit/Tests/Fixtures/key-remap/scenarios.json`).
//!
//! The remapper stands right after a client has found a key's wire code and before it decides who gets the key (the local
//! input method, the system's shortcuts, DeskMelt's own). A press of a key with a rule is sent as the rule's `to`; the rule is
//! not applied to the result of another rule. What the press was sent as is remembered until its release, so that a change of
//! the rules, or of the modifiers, in between does not leave a key down. Several physical keys can have the same target, and a
//! key without a rule can be that target too: the target goes down with its first holder and up with its last.
//!
//! Not remapped: the modifier keys, Caps Lock (a state, not a key: out of scope, user decision 2026-11-23) and the Globe key,
//! as a source or as a target. A rule that cannot work is dropped when the rules are read, one by one.

use std::collections::{BTreeSet, HashMap};

use dm_core::keymap::{flags, mac};
use dm_protocol::{InputEvent, ServerPlatform};
use serde_json::{json, Value};

/// The flags of the modifiers a rule may add (`shift`, `control`, `option`, `command`); every other bit (Fn, the numeric pad,
/// Caps Lock) is dropped.
pub const RULE_MODIFIERS: u64 = flags::SHIFT | flags::CONTROL | flags::OPTION | flags::COMMAND;

/// The modifiers a rule may send with its key, in the order the key mapping screens list them (Control, Option, Shift, Command).
pub const MODIFIER_ORDER: [u64; 4] = [flags::CONTROL, flags::OPTION, flags::SHIFT, flags::COMMAND];

const MODIFIER_NAMES: [(&str, u64); 4] =
    [("shift", flags::SHIFT), ("control", flags::CONTROL), ("option", flags::OPTION), ("command", flags::COMMAND)];

/// A key and the modifiers pressed with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub key_code: u16,
    /// Only the bits of [`RULE_MODIFIERS`].
    pub modifiers: u64,
}

// parity: P-key-remap
/// One rule: the key `from`, sent as `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyRemapRule {
    pub from: u16,
    pub to: KeyChord,
}

/// Whether a key can be the source and the target of a rule (not a modifier key, Caps Lock or the Fn / Globe key).
pub fn is_remappable(key_code: u16) -> bool {
    !is_unremappable(key_code)
}

/// Whether a key can be neither the source nor the target of a rule: the modifiers, Caps Lock, the Fn / Globe key.
fn is_unremappable(key_code: u16) -> bool {
    matches!(
        key_code,
        mac::SHIFT | mac::RIGHT_SHIFT | mac::CONTROL | mac::RIGHT_CONTROL | mac::OPTION | mac::RIGHT_OPTION | mac::COMMAND | mac::RIGHT_COMMAND
            | mac::CAPS_LOCK | mac::FUNCTION
    )
}

/// The rules of both kinds of servers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyRemapSet {
    pub mac_server: Vec<KeyRemapRule>,
    pub windows_server: Vec<KeyRemapRule>,
}

impl KeyRemapSet {
    /// The rules for the servers of a platform.
    pub fn rules(&self, platform: ServerPlatform) -> &[KeyRemapRule] {
        match platform {
            ServerPlatform::MacOs => &self.mac_server,
            ServerPlatform::Windows => &self.windows_server,
        }
    }

    /// Reads the rules from a file (none yet, or a file that cannot be read: no rules).
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).map(|text| Self::from_json(&text)).unwrap_or_default()
    }

    /// Writes the rules to a file.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, self.to_json())
    }

    /// Adds a rule for the servers of a platform, replacing the one the key has. False (nothing changes) for a rule that
    /// cannot work: a modifier key, Caps Lock or the Fn key as the source or the target, or a key sent as itself.
    pub fn add(&mut self, platform: ServerPlatform, rule: KeyRemapRule) -> bool {
        if is_unremappable(rule.from) || is_unremappable(rule.to.key_code) || rule.to.key_code == rule.from {
            return false;
        }
        let rule = KeyRemapRule { from: rule.from, to: KeyChord { key_code: rule.to.key_code, modifiers: rule.to.modifiers & RULE_MODIFIERS } };
        let rules = self.rules_mut(platform);
        match rules.iter_mut().find(|existing| existing.from == rule.from) {
            Some(existing) => *existing = rule,
            None => rules.push(rule),
        }
        true
    }

    /// Removes the rule of a key. False when it had none.
    pub fn remove(&mut self, platform: ServerPlatform, from: u16) -> bool {
        let rules = self.rules_mut(platform);
        let before = rules.len();
        rules.retain(|rule| rule.from != from);
        rules.len() != before
    }

    fn rules_mut(&mut self, platform: ServerPlatform) -> &mut Vec<KeyRemapRule> {
        match platform {
            ServerPlatform::MacOs => &mut self.mac_server,
            ServerPlatform::Windows => &mut self.windows_server,
        }
    }

    /// Reads the rules (`{"macServer": [...], "windowsServer": [...]}`; a rule is `{"from": 257, "to": {"keyCode": 102,
    /// "modifiers": ["command"]}}`). A rule that cannot work (an unremappable key, an unknown modifier name, a missing field, a
    /// second rule for a key) is dropped and the others are kept; text that is not JSON gives no rules.
    pub fn from_json(text: &str) -> Self {
        let Ok(root) = serde_json::from_str::<Value>(text) else { return Self::default() };
        Self { mac_server: read_rules(root.get("macServer")), windows_server: read_rules(root.get("windowsServer")) }
    }

    /// The JSON that [`KeyRemapSet::from_json`] reads.
    pub fn to_json(&self) -> String {
        let write = |rules: &[KeyRemapRule]| -> Vec<Value> {
            rules
                .iter()
                .map(|rule| {
                    let names: Vec<&str> = MODIFIER_NAMES.iter().filter(|(_, flag)| rule.to.modifiers & flag != 0).map(|(name, _)| *name).collect();
                    json!({"from": rule.from, "to": {"keyCode": rule.to.key_code, "modifiers": names}})
                })
                .collect()
        };
        json!({"macServer": write(&self.mac_server), "windowsServer": write(&self.windows_server)}).to_string()
    }
}

fn read_rules(value: Option<&Value>) -> Vec<KeyRemapRule> {
    let Some(items) = value.and_then(Value::as_array) else { return Vec::new() };
    let mut rules: Vec<KeyRemapRule> = Vec::new();
    for item in items {
        let Some(rule) = read_rule(item) else { continue };
        if rules.iter().all(|kept| kept.from != rule.from) {
            rules.push(rule);
        }
    }
    rules
}

fn read_rule(item: &Value) -> Option<KeyRemapRule> {
    let from = u16::try_from(item.get("from")?.as_u64()?).ok()?;
    let to = item.get("to")?;
    let key_code = u16::try_from(to.get("keyCode")?.as_u64()?).ok()?;
    if is_unremappable(from) || is_unremappable(key_code) || key_code == from {
        return None;
    }
    let mut modifiers = 0;
    for name in to.get("modifiers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
        modifiers |= MODIFIER_NAMES.iter().find(|(known, _)| Some(*known) == name.as_str())?.1;
    }
    Some(KeyRemapRule { from, to: KeyChord { key_code, modifiers } })
}

/// How the key of a source behaves: a key that is held, or one whose own events say only that it was pressed (半角/全角, and
/// the Windows keyboard's ひらがな and 英数, whose release Windows never reports): one press and release of the target each
/// time it is pressed, and its repeats and release are nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Held,
    Tap,
}

/// What the client does with an event of a physical key after [`KeyRemapper::apply`].
#[derive(Clone, Debug, PartialEq)]
pub enum Remapped {
    /// The key has no rule: the client goes on as it would without remapping.
    Pass,
    /// The key has no rule but its target is held by a rule: the client sends nothing for the key now.
    Suppress,
    /// Send these events instead of the key's own (possibly none: the target is held by another key).
    Send(Vec<InputEvent>),
}

/// What a held key was sent as.
#[derive(Clone, Copy, Debug)]
struct Held {
    target: u16,
    /// The modifiers of the press, which its repeats and release carry too.
    modifiers: u64,
}

/// Applies the rules of one platform to the keys, and remembers what is held.
#[derive(Clone, Debug, Default)]
pub struct KeyRemapper {
    rules: HashMap<u16, KeyChord>,
    /// The keys held as the target of a rule, by the physical key's identity.
    held: HashMap<i32, Held>,
    /// The keys without a rule that are down, by identity: they count as holders of their own key.
    natural: HashMap<i32, u16>,
    /// Who holds each key on the server: the identities of the physical keys.
    holders: HashMap<u16, BTreeSet<i32>>,
    /// Who sent each held key down: the up is sent by the same side, or by this remapper when that one cannot.
    down_by: HashMap<u16, DownBy>,
}

/// Who sent a key down on the server.
#[derive(Clone, Copy, Debug)]
enum DownBy {
    /// A rule's key did (this remapper), with the modifiers of the press.
    Remapper(u64),
    /// The client did, for the physical key with this identity (a key without a rule, passed on), with the modifiers of the press.
    Client(i32, u64),
}

impl KeyRemapper {
    pub fn new(rules: &[KeyRemapRule]) -> Self {
        Self { rules: rules.iter().map(|rule| (rule.from, rule.to)).collect(), ..Self::default() }
    }

    /// Takes other rules (another server's platform, or the user's change). What is held stays as it was sent.
    pub fn set_rules(&mut self, rules: &[KeyRemapRule]) {
        self.rules = rules.iter().map(|rule| (rule.from, rule.to)).collect();
    }

    /// Whether the key has a rule.
    pub fn has_rule(&self, key_code: u16) -> bool {
        self.rules.contains_key(&key_code)
    }

    /// Whether the physical key is recorded as down (a client that cannot tell a repeat from a press asks, as Windows'
    /// keyboard hook cannot).
    pub fn is_tracking(&self, identity: i32) -> bool {
        self.held.contains_key(&identity) || self.natural.contains_key(&identity)
    }

    /// What to do with an event of a physical key. `identity` tells a key from another (a scan code, or minus the key code
    /// where there is none); `key_code` is its wire code; `modifiers` the `CGEventFlags` held with it.
    pub fn apply(&mut self, identity: i32, key_code: u16, kind: SourceKind, is_down: bool, is_repeat: bool, modifiers: u64) -> Remapped {
        // A new press of a key that is recorded as down (its release was lost) starts afresh: what it held is let go.
        let mut stale_release = Vec::new();
        if is_down && !is_repeat {
            if let Some(held) = self.held.remove(&identity) {
                stale_release = self.release_holder(identity, held.target);
            } else if let Some(target) = self.natural.remove(&identity) {
                self.forget_natural_holder(identity, target);
            }
        }
        let result = self.apply_recorded(identity, key_code, kind, is_down, is_repeat, modifiers);
        if stale_release.is_empty() {
            return result;
        }
        match result {
            Remapped::Send(mut events) => {
                stale_release.append(&mut events);
                Remapped::Send(stale_release)
            }
            Remapped::Pass | Remapped::Suppress => Remapped::Send(stale_release),
        }
    }

    /// A key without a rule is no longer down: it stops holding its key (the client keeps track of its own press).
    fn forget_natural_holder(&mut self, identity: i32, target: u16) {
        let Some(holders) = self.holders.get_mut(&target) else { return };
        holders.remove(&identity);
        if holders.is_empty() {
            self.holders.remove(&target);
            if matches!(self.down_by.get(&target), Some(DownBy::Client(sender, _)) if *sender == identity) {
                self.down_by.remove(&target);
            }
        }
    }

    fn apply_recorded(&mut self, identity: i32, key_code: u16, kind: SourceKind, is_down: bool, is_repeat: bool, modifiers: u64) -> Remapped {
        // A key that went down as a rule's source keeps the rule it went down with.
        if let Some(held) = self.held.get(&identity).copied() {
            if is_down {
                return Remapped::Send(if is_repeat { vec![key_event(held.target, true, true, held.modifiers)] } else { Vec::new() });
            }
            self.held.remove(&identity);
            return Remapped::Send(self.release_holder(identity, held.target));
        }
        if let Some(&target) = self.natural.get(&identity) {
            return self.apply_natural(identity, target, is_down, is_repeat, modifiers);
        }
        // A tap source: the press is one press and release of the target; its repeats and its release are nothing.
        if let Some(chord) = self.rules.get(&key_code).copied().filter(|_| kind == SourceKind::Tap) {
            if !is_down || is_repeat {
                return Remapped::Send(Vec::new());
            }
            // The target goes down with its first holder and up with its last: another key that holds it keeps it down, and a
            // tap would let it go (R1 of the review of 2026-11-24).
            if self.holders.get(&chord.key_code).is_some_and(|holders| !holders.is_empty()) {
                return Remapped::Send(Vec::new());
            }
            let modifiers = (modifiers & RULE_MODIFIERS) | chord.modifiers;
            return Remapped::Send(vec![key_event(chord.key_code, true, false, modifiers), key_event(chord.key_code, false, false, modifiers)]);
        }
        if !is_down {
            return Remapped::Pass;
        }
        // A tap source without a rule is no key that is held (its release may never come): the client goes on as before.
        if kind == SourceKind::Tap && !self.rules.contains_key(&key_code) {
            return Remapped::Pass;
        }
        match self.rules.get(&key_code).copied() {
            Some(chord) => {
                let modifiers = (modifiers & RULE_MODIFIERS) | chord.modifiers;
                if is_repeat {
                    return Remapped::Send(Vec::new());
                }
                self.held.insert(identity, Held { target: chord.key_code, modifiers });
                let holders = self.holders.entry(chord.key_code).or_default();
                let was_up = holders.is_empty();
                holders.insert(identity);
                if was_up {
                    self.down_by.insert(chord.key_code, DownBy::Remapper(modifiers));
                    Remapped::Send(vec![key_event(chord.key_code, true, false, modifiers)])
                } else {
                    Remapped::Send(Vec::new())
                }
            }
            None => self.apply_natural(identity, key_code, is_down, is_repeat, modifiers),
        }
    }

    /// A key without a rule: it joins the holders of its own key.
    fn apply_natural(&mut self, identity: i32, key_code: u16, is_down: bool, is_repeat: bool, modifiers: u64) -> Remapped {
        if is_down {
            if is_repeat {
                return if self.holders.get(&key_code).is_some_and(|holders| holders.len() > 1) { Remapped::Suppress } else { Remapped::Pass };
            }
            let holders = self.holders.entry(key_code).or_default();
            let held_by_others = !holders.is_empty();
            holders.insert(identity);
            self.natural.insert(identity, key_code);
            if held_by_others {
                return Remapped::Suppress;
            }
            self.down_by.insert(key_code, DownBy::Client(identity, modifiers & RULE_MODIFIERS));
            return Remapped::Pass;
        }
        self.natural.remove(&identity);
        let Some(holders) = self.holders.get_mut(&key_code) else { return Remapped::Pass };
        holders.remove(&identity);
        if !holders.is_empty() {
            return Remapped::Suppress;
        }
        self.holders.remove(&key_code);
        match self.down_by.remove(&key_code) {
            // The client sent it down for this very key: its release goes through the client.
            Some(DownBy::Client(sender, _)) if sender == identity => Remapped::Pass,
            Some(DownBy::Client(_, modifiers) | DownBy::Remapper(modifiers)) => Remapped::Send(vec![key_event(key_code, false, false, modifiers)]),
            None => Remapped::Pass,
        }
    }

    /// A key of a rule is let go: the target goes up with its last holder.
    fn release_holder(&mut self, identity: i32, target: u16) -> Vec<InputEvent> {
        let Some(holders) = self.holders.get_mut(&target) else { return Vec::new() };
        holders.remove(&identity);
        if !holders.is_empty() {
            return Vec::new();
        }
        self.holders.remove(&target);
        // Whoever sent the target down, the client cannot send it up now (the key that did has been let go and held back):
        // this remapper does.
        match self.down_by.remove(&target) {
            Some(DownBy::Client(_, modifiers) | DownBy::Remapper(modifiers)) => vec![key_event(target, false, false, modifiers)],
            None => Vec::new(),
        }
    }

    /// Lets go of what the rules hold (the window stops getting keys), once, and forgets every key held.
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        // The client lets go of what it sent down itself (its own release of everything held).
        let mut targets: Vec<(u16, u64)> = self
            .down_by
            .drain()
            .filter_map(|(key_code, by)| if let DownBy::Remapper(modifiers) = by { Some((key_code, modifiers)) } else { None })
            .collect();
        targets.sort_unstable();
        self.held.clear();
        self.natural.clear();
        self.holders.clear();
        targets.into_iter().map(|(key_code, modifiers)| key_event(key_code, false, false, modifiers)).collect()
    }
}

fn key_event(key_code: u16, is_down: bool, is_repeat: bool, modifiers: u64) -> InputEvent {
    InputEvent::Key { key_code, is_down, is_repeat, modifiers }
}

/// The name of a wire key code as the key remapping screen shows it: letters, digits, punctuation, the editing and cursor
/// keys, F1…F20, the JIS keys (英数, かな, 変換, 無変換, 半角/全角, カタカナひらがな) and `#<code>` for any other. The same table
/// is in Swift (`KeyRemap.keyName`) and both are tested against `Tests/Fixtures/key-remap/key-names.json`.
pub fn key_name(key_code: u16) -> String {
    let name = match key_code {
        0x00 => "A", 0x0B => "B", 0x08 => "C", 0x02 => "D", 0x0E => "E", 0x03 => "F", 0x05 => "G", 0x04 => "H", 0x22 => "I",
        0x26 => "J", 0x28 => "K", 0x25 => "L", 0x2E => "M", 0x2D => "N", 0x1F => "O", 0x23 => "P", 0x0C => "Q", 0x0F => "R",
        0x01 => "S", 0x11 => "T", 0x20 => "U", 0x09 => "V", 0x0D => "W", 0x07 => "X", 0x10 => "Y", 0x06 => "Z",
        0x12 => "1", 0x13 => "2", 0x14 => "3", 0x15 => "4", 0x17 => "5", 0x16 => "6", 0x1A => "7", 0x1C => "8", 0x19 => "9", 0x1D => "0",
        0x1B => "-", 0x18 => "=", 0x21 => "[", 0x1E => "]", 0x2A => "\\", 0x29 => ";", 0x27 => "'", 0x32 => "`", 0x2B => ",", 0x2F => ".", 0x2C => "/",
        0x31 => "Space", 0x24 => "Return", 0x4C => "Enter", 0x30 => "Tab", 0x33 => "Delete", 0x75 => "Forward Delete", 0x35 => "Esc",
        0x7B => "←", 0x7C => "→", 0x7D => "↓", 0x7E => "↑", 0x73 => "Home", 0x77 => "End", 0x74 => "Page Up", 0x79 => "Page Down", 0x72 => "Insert",
        0x7A => "F1", 0x78 => "F2", 0x63 => "F3", 0x76 => "F4", 0x60 => "F5", 0x61 => "F6", 0x62 => "F7", 0x64 => "F8", 0x65 => "F9",
        0x6D => "F10", 0x67 => "F11", 0x6F => "F12", 0x69 => "F13", 0x6B => "F14", 0x71 => "F15", 0x6A => "F16", 0x40 => "F17",
        0x4F => "F18", 0x50 => "F19", 0x5A => "F20",
        mac::JIS_EISU => "英数", mac::JIS_KANA => "かな", mac::HENKAN => "変換", mac::MUHENKAN => "無変換",
        mac::INPUT_METHOD_TOGGLE => "半角/全角", mac::KATAKANA_HIRAGANA => "カタカナひらがな",
        0x5D => "¥", 0x5E => "ろ", 0x5F => "テンキーの,",
        _ => return format!("#{key_code}"),
    };
    name.to_string()
}

/// A chord as the screen shows it: the modifiers in the Mac's order (⌃⌥⇧⌘), then the key.
pub fn chord_name(chord: KeyChord) -> String {
    let mut name = String::new();
    for (symbol, flag) in [("⌃", flags::CONTROL), ("⌥", flags::OPTION), ("⇧", flags::SHIFT), ("⌘", flags::COMMAND)] {
        if chord.modifiers & flag != 0 {
            name.push_str(symbol);
        }
    }
    name + &key_name(chord.key_code)
}

/// A chord in words (`Control+Option+Shift+Command+B`), for a screen whose font has no glyph for ⌃⌥⇧⌘ (the Windows dialogs).
pub fn chord_text(chord: KeyChord) -> String {
    let mut text = String::new();
    for (word, flag) in [("Control", flags::CONTROL), ("Option", flags::OPTION), ("Shift", flags::SHIFT), ("Command", flags::COMMAND)] {
        if chord.modifiers & flag != 0 {
            text.push_str(word);
            text.push('+');
        }
    }
    text + &key_name(chord.key_code)
}

/// The caps of a chord for a screen that draws keys (the Windows settings): the modifier words in the Mac's order, then the key.
pub fn chord_caps(chord: KeyChord) -> Vec<String> {
    let mut caps: Vec<String> = [("Control", flags::CONTROL), ("Option", flags::OPTION), ("Shift", flags::SHIFT), ("Command", flags::COMMAND)]
        .into_iter()
        .filter(|(_, flag)| chord.modifiers & flag != 0)
        .map(|(word, _)| word.to_string())
        .collect();
    caps.push(key_name(chord.key_code));
    caps
}

/// The keys the key mapping screen offers as a target besides the ones that are pressed: the keys a keyboard may not have
/// (the input method keys, F13…F20). The same list as Swift's `KeyRemap.targetChoices`; the Globe key is not in it (it is
/// never sent to the remote machine, G-63).
pub fn target_choices() -> [u16; 14] {
    [
        mac::JIS_EISU, mac::JIS_KANA, mac::HENKAN, mac::MUHENKAN, mac::INPUT_METHOD_TOGGLE, mac::KATAKANA_HIRAGANA,
        0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ]
}

#[cfg(test)]
mod chord_caps_tests {
    use super::*;

    #[test]
    fn the_caps_are_the_words_of_the_chord_text_one_by_one() {
        let chord = KeyChord { key_code: 0x08, modifiers: flags::CONTROL | flags::OPTION };
        assert_eq!(chord_caps(chord), ["Control", "Option", "C"]);
        assert_eq!(chord_caps(chord).join("+"), chord_text(chord));
        let plain = KeyChord { key_code: mac::JIS_KANA, modifiers: 0 };
        assert_eq!(chord_caps(plain), [key_name(mac::JIS_KANA)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags_from_names(names: &[Value]) -> u64 {
        let numeric_pad = 0x0020_0000;
        names
            .iter()
            .filter_map(Value::as_str)
            .map(|name| match name {
                "shift" => flags::SHIFT,
                "control" => flags::CONTROL,
                "option" => flags::OPTION,
                "command" => flags::COMMAND,
                "capsLock" => flags::CAPS_LOCK,
                "function" => flags::FUNCTION,
                "numericPad" => numeric_pad,
                other => panic!("unknown modifier name {other}"),
            })
            .fold(0, |sum, flag| sum | flag)
    }

    fn names_of(modifiers: u64) -> Vec<&'static str> {
        MODIFIER_NAMES.iter().filter(|(_, flag)| modifiers & flag != 0).map(|(name, _)| *name).collect()
    }

    /// What a step must give, in the fixture's words.
    fn describe(result: &Remapped) -> Value {
        match result {
            Remapped::Pass => json!({"result": "pass"}),
            Remapped::Suppress => json!({"result": "suppress"}),
            Remapped::Send(events) => {
                let events: Vec<Value> = events
                    .iter()
                    .map(|event| match event {
                        InputEvent::Key { key_code, is_down, is_repeat, modifiers } => {
                            json!({"key": key_code, "down": is_down, "repeat": is_repeat, "modifiers": names_of(*modifiers)})
                        }
                        other => panic!("not a key event: {other:?}"),
                    })
                    .collect();
                json!({"result": "remap", "events": events})
            }
        }
    }

    fn normalized(expected: &Value) -> Value {
        if expected["result"] != "remap" {
            return expected.clone();
        }
        let events: Vec<Value> = expected["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| json!({"key": event["key"], "down": event["down"], "repeat": event["repeat"], "modifiers": event["modifiers"]}))
            .collect();
        json!({"result": "remap", "events": events})
    }

    #[test]
    fn the_scenarios_shared_with_swift_give_the_same_results() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/key-remap/scenarios.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        let set = KeyRemapSet::from_json(&fixture["rules"].to_string());
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let platform = if case["platform"] == "windows" { ServerPlatform::Windows } else { ServerPlatform::MacOs };
            let mut remapper = KeyRemapper::new(set.rules(platform));
            let steps = case["steps"].as_array().unwrap();
            let expected = case["expected"].as_array().unwrap();
            assert_eq!(steps.len(), expected.len(), "{name}");
            for (index, (step, want)) in steps.iter().zip(expected).enumerate() {
                let got = if step["releaseAll"] == true {
                    describe(&Remapped::Send(remapper.release_all()))
                } else {
                    let kind = if step["tap"] == true { SourceKind::Tap } else { SourceKind::Held };
                    let modifiers = flags_from_names(step["modifiers"].as_array().map(Vec::as_slice).unwrap_or_default());
                    let result = remapper.apply(
                        step["id"].as_i64().unwrap() as i32,
                        step["key"].as_u64().unwrap() as u16,
                        kind,
                        step["down"].as_bool().unwrap(),
                        step["repeat"].as_bool().unwrap_or(false),
                        modifiers,
                    );
                    describe(&result)
                };
                assert_eq!(got, normalized(want), "{name}: step {index}");
            }
        }
    }

    #[test]
    fn rules_that_cannot_work_are_dropped_one_by_one() {
        let set = KeyRemapSet::from_json(
            r#"{"macServer": [
                {"from": 55, "to": {"keyCode": 0, "modifiers": []}},
                {"from": 1, "to": {"keyCode": 57, "modifiers": []}},
                {"from": 2, "to": {"keyCode": 2, "modifiers": []}},
                {"from": 3, "to": {"keyCode": 4, "modifiers": ["command", "hyper"]}},
                {"from": 5},
                {"from": 6, "to": {"keyCode": 7, "modifiers": ["shift", "command"]}},
                {"from": 6, "to": {"keyCode": 8, "modifiers": []}}
            ]}"#,
        );
        assert_eq!(set.mac_server, vec![KeyRemapRule { from: 6, to: KeyChord { key_code: 7, modifiers: flags::SHIFT | flags::COMMAND } }]);
        assert!(set.windows_server.is_empty());
        assert_eq!(KeyRemapSet::from_json("not json"), KeyRemapSet::default());
    }

    #[test]
    fn the_json_that_is_written_is_read_back() {
        let set = KeyRemapSet {
            mac_server: vec![KeyRemapRule { from: 257, to: KeyChord { key_code: 102, modifiers: 0 } }],
            windows_server: vec![KeyRemapRule { from: 104, to: KeyChord { key_code: 123, modifiers: flags::CONTROL | flags::OPTION | flags::COMMAND } }],
        };
        assert_eq!(KeyRemapSet::from_json(&set.to_json()), set);
        assert!(set.to_json().contains(r#""modifiers":["control","option","command"]"#), "{}", set.to_json());
    }

    #[test]
    fn the_rules_of_each_platform_are_the_ones_asked_for() {
        let set = KeyRemapSet::from_json(r#"{"macServer": [{"from": 1, "to": {"keyCode": 2, "modifiers": []}}]}"#);
        assert_eq!(set.rules(ServerPlatform::MacOs).len(), 1);
        assert!(set.rules(ServerPlatform::Windows).is_empty());
    }

    #[test]
    fn the_key_names_are_those_of_the_fixture_shared_with_swift() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/key-remap/key-names.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        for key in fixture["keys"].as_array().unwrap() {
            let code = key["code"].as_u64().unwrap() as u16;
            assert_eq!(key_name(code), key["name"].as_str().unwrap(), "code {code}");
        }
        for chord in fixture["chords"].as_array().unwrap() {
            let modifiers = flags_from_names(chord["modifiers"].as_array().unwrap());
            let key_chord = KeyChord { key_code: chord["key"].as_u64().unwrap() as u16, modifiers };
            assert_eq!(chord_name(key_chord), chord["name"].as_str().unwrap());
        }
    }

    #[test]
    fn a_rule_is_added_replaced_and_removed_and_an_impossible_one_is_refused() {
        let mut set = KeyRemapSet::default();
        let rule = |from, to| KeyRemapRule { from, to: KeyChord { key_code: to, modifiers: flags::FUNCTION | flags::COMMAND } };
        assert!(set.add(ServerPlatform::Windows, rule(104, 256)));
        assert!(set.add(ServerPlatform::Windows, rule(104, 257)), "the key's rule is replaced");
        assert_eq!(set.windows_server, vec![KeyRemapRule { from: 104, to: KeyChord { key_code: 257, modifiers: flags::COMMAND } }]);
        for refused in [rule(55, 1), rule(1, 57), rule(1, 63), rule(3, 3)] {
            assert!(!set.add(ServerPlatform::MacOs, refused), "{refused:?}");
        }
        assert!(set.mac_server.is_empty());
        assert!(!set.remove(ServerPlatform::MacOs, 104));
        assert!(set.remove(ServerPlatform::Windows, 104));
        assert!(set.windows_server.is_empty());
        assert!(is_remappable(0x00) && !is_remappable(mac::CAPS_LOCK) && !is_remappable(mac::COMMAND) && !is_remappable(mac::FUNCTION));
    }

    #[test]
    fn a_chord_in_words_has_the_modifiers_in_the_macs_order() {
        assert_eq!(chord_text(KeyChord { key_code: 0x0B, modifiers: 0 }), "B");
        assert_eq!(chord_text(KeyChord { key_code: 0x00, modifiers: flags::COMMAND | flags::CONTROL }), "Control+Command+A");
        assert_eq!(
            chord_text(KeyChord { key_code: 0x7B, modifiers: flags::SHIFT | flags::OPTION | flags::CONTROL | flags::COMMAND }),
            "Control+Option+Shift+Command+←"
        );
    }

    #[test]
    fn the_targets_to_choose_are_keys_a_rule_may_send_and_not_the_globe() {
        let choices = target_choices();
        assert!(choices.iter().all(|code| is_remappable(*code)));
        assert!(!choices.contains(&mac::FUNCTION));
        assert!(choices.contains(&mac::INPUT_METHOD_TOGGLE) && choices.contains(&mac::MUHENKAN));
        let unique: std::collections::BTreeSet<u16> = choices.into_iter().collect();
        assert_eq!(unique.len(), 14);
    }
}
