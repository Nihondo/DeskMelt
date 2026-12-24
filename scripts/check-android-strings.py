#!/usr/bin/env python3
"""Compare the Android client's wording with the Apple clients' (the reference, docs/done/ux-parity-policy-20261118.md).

An Android string whose English text is one of the Apple catalog's English keys must have the same Japanese text as the
Apple catalog's. Strings with no counterpart are listed as Android-only (not a failure: they are for things only Android
has). Placeholders are compared without their kind and position (`%@`, `%lld`, `%1$s`, `%2$d` are all `%`).

  python3 scripts/check-android-strings.py            # one status line, then the differences
  python3 scripts/check-android-strings.py --only     # also list the Android-only strings

The Windows client's wording, which should read like the Mac's, is compared the same way and reported as WARN: it never
changes the exit code, and the words that name the operating system on purpose are listed in WINDOWS_OWN_WORDS. Its
sentences are moving into dm-client-core's catalog (`resources/locales/ja.json`, the English sentence is the key; G-83 A):
every catalog entry whose key is an Apple English text is compared by key. Sentences not moved yet are found as
`(English, Japanese)` pairs in dm-client-core's main_view.rs, settings_form.rs, client_menu.rs and mcp_setup.rs and in the
Windows client's sources. A Rust `{name}` argument counts as a placeholder.

Also checked:
- The English names Kotlin translates by comparing strings (`presetDisplayName`, `gamepadProfileDisplayName`, `controlName` and
  `partName` in KeyPaletteSettings.kt) cover every built-in name Rust and Swift give (the presets and profiles of
  `Tests/Fixtures/client/built-in-presets.json`, `PadControl::english_name` and `PadMouseAction::english_name` in
  dm-client-core's gamepad_keys.rs): a name that is not covered is shown in English. Failure.
- Android strings that nothing uses (no `R.string.<name>` in Kotlin, no `@string/<name>` in the resources): WARN.
- Android-only English texts that are an Apple English text but for upper and lower case: WARN (one of them drifted).

Exit code 1 when a shared Android English text has a different Japanese text, a Japanese text is missing or left over
without its English one, or a built-in name is not translated.
"""
import argparse
import pathlib
import re
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent
APPLE = ROOT / "Packages/DeskMeltKit/Sources/DMLocalization/Resources"
ANDROID = ROOT / "Apps/DeskMeltAndroid/app/src/main/res"

STRINGS_LINE = re.compile(r'^"((?:[^"\\]|\\.)*)"\s*=\s*"((?:[^"\\]|\\.)*)"\s*;\s*$')
WINDOWS = ROOT / "Apps/DeskMeltRust/crates/dm-client-core/src"
WINDOWS_FILES = ("main_view.rs", "settings_form.rs", "client_menu.rs", "mcp_setup.rs")
WINDOWS_APP = ROOT / "Apps/DeskMeltRust/crates/deskmelt-client-win/src"
# Texts that differ from the Mac's on purpose (they name the operating system).
WINDOWS_OWN_WORDS = {"Use This PC's Input Method"}
RUST_PAIR = re.compile(r'\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)')
RUST_CALL_PAIR = re.compile(r'\b(?:item|tr|launch_text)\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*[,)]')
PLACEHOLDER = re.compile(r"%(?:\d+\$)?(?:\.\d+)?(?:ll|l)?[@dsdf]|\{[A-Za-z_][A-Za-z0-9_]*\}")
RUST_CATALOG = ROOT / "Apps/DeskMeltRust/crates/dm-client-core/resources/locales/ja.json"
KOTLIN = ROOT / "Apps/DeskMeltAndroid/app/src/main/java/com/dmng/deskmelt/android"
PALETTE_SETTINGS = KOTLIN / "KeyPaletteSettings.kt"
BUILT_IN_PRESETS = ROOT / "Packages/DeskMeltKit/Tests/Fixtures/client/built-in-presets.json"
GAMEPAD_KEYS = ROOT / "Apps/DeskMeltRust/crates/dm-client-core/src/gamepad_keys.rs"


def unescape(text: str) -> str:
    return text.replace('\\"', '"').replace("\\'", "'").replace("\\n", "\n").replace("\\\\", "\\")


def normal(text: str) -> str:
    """The text with every placeholder as `%`, and no difference in the apostrophe or the ellipsis."""
    text = PLACEHOLDER.sub("%", unescape(text))
    return text.replace("’", "'").replace("...", "…").strip()


def apple_catalog(language: str) -> dict:
    result = {}
    path = APPLE / f"{language}.lproj/Localizable.strings"
    for line in path.read_text(encoding="utf-8").splitlines():
        match = STRINGS_LINE.match(line.strip())
        if match:
            result[normal(match.group(1))] = normal(match.group(2))
    return result


def android_strings(folder: str) -> dict:
    tree = ET.parse(ANDROID / folder / "strings.xml")
    return {item.get("name"): normal("".join(item.itertext())) for item in tree.getroot().iter("string")}


def windows_differences(apple_ja: dict) -> list:
    import json
    result = []
    seen = set()
    for english, japanese in json.loads(RUST_CATALOG.read_text(encoding="utf-8")).items():
        english, japanese = normal(english), normal(japanese)
        if english not in WINDOWS_OWN_WORDS and english in apple_ja and apple_ja[english] != japanese:
            entry = (RUST_CATALOG.name, english, japanese, apple_ja[english])
            seen.add(entry)
            result.append(entry)
    sources = [(WINDOWS / name) for name in WINDOWS_FILES] + sorted(WINDOWS_APP.rglob("*.rs"))
    for path in sources:
        text = path.read_text(encoding="utf-8")
        pairs = RUST_PAIR.findall(text) + RUST_CALL_PAIR.findall(text)
        for english, japanese in pairs:
            english, japanese = normal(english), normal(japanese)
            if english in WINDOWS_OWN_WORDS or english not in apple_ja:
                continue
            if apple_ja[english] != japanese:
                entry = (path.name, english, japanese, apple_ja[english])
                if entry not in seen:
                    seen.add(entry)
                    result.append(entry)
    return result


def kotlin_when_keys(function: str) -> set:
    """The string cases (`"Standard" ->`) of a Kotlin function in KeyPaletteSettings.kt, up to the end of the function."""
    text = PALETTE_SETTINGS.read_text(encoding="utf-8")
    start = re.search(rf"fun {function}\(", text)
    if not start:
        return set()
    end = text.find("\n}\n", start.end())
    if end < 0:
        end = len(text)
    return {unescape(key) for key in re.findall(r'^\s*"((?:[^"\\]|\\.)*)"\s*->', text[start.end():end], re.MULTILINE)}


def rust_english_names(enum: str) -> set:
    """The names of `impl <enum>`'s `english_name` in gamepad_keys.rs."""
    text = GAMEPAD_KEYS.read_text(encoding="utf-8")
    block = text[text.index(f"impl {enum} {{"):]
    block = block[block.index("fn english_name"):]
    block = block[:block.index("\n    }\n")]
    return set(re.findall(r'Self::\w+ => "((?:[^"\\]|\\.)*)"', block))


def untranslated_built_in_names() -> list:
    """(function, name) for each built-in English name that the Kotlin function would show untranslated."""
    import json
    table = json.loads(BUILT_IN_PRESETS.read_text(encoding="utf-8"))
    wanted = {
        "presetDisplayName": {preset["name"] for preset in table["keyPalettePresets"]},
        "gamepadProfileDisplayName": {profile["name"] for profile in table["gamepadProfiles"]},
        "controlName": rust_english_names("PadControl") - {"A", "B", "X", "Y"},
        "partName": rust_english_names("PadMouseAction"),
    }
    return [(function, name) for function, names in wanted.items() for name in sorted(names - kotlin_when_keys(function))]


def unused_android_strings(names) -> list:
    used = set()
    for path in KOTLIN.rglob("*.kt"):
        used.update(re.findall(r"R\.string\.(\w+)", path.read_text(encoding="utf-8")))
    # The resources and the manifest (the app's label) refer to strings by `@string/` (review R13).
    for path in [*ANDROID.rglob("*.xml"), ANDROID.parent / "AndroidManifest.xml"]:
        if path.is_file():
            used.update(re.findall(r"@string/(\w+)", path.read_text(encoding="utf-8")))
    return sorted(name for name in names if name not in used)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--only", action="store_true", help="also list the Android-only strings")
    arguments = parser.parse_args()

    apple_en, apple_ja = apple_catalog("en"), apple_catalog("ja")
    android_en, android_ja = android_strings("values"), android_strings("values-ja")
    # The English catalog's values are the keys themselves for the sentences; the Japanese one is looked up by the key.
    same, different, missing_ja, only = [], [], [], []
    for name, english in sorted(android_en.items()):
        if name not in android_ja:
            missing_ja.append(name)
        japanese = android_ja.get(name, "")
        if english in apple_ja:
            expected = apple_ja[english]
            if japanese == expected:
                same.append(name)
            else:
                different.append((name, english, japanese, expected))
        else:
            only.append(name)
    # A Japanese string whose English one is gone is left over (review R13).
    extra_ja = sorted(set(android_ja) - set(android_en))
    status = "OK  " if not different and not missing_ja and not extra_ja else "DIFF"
    print(f"{status} {len(same)} shared and the same, {len(different)} different, {len(missing_ja)} missing ja, "
          f"{len(only)} Android-only (of {len(android_en)}; the Apple catalog has {len(apple_en)} English texts)")
    for name, english, japanese, expected in different:
        print(f"  {name}: {english!r}\n    android: {japanese}\n    apple:   {expected}")
    for name in missing_ja:
        print(f"  missing in values-ja: {name} = {android_en[name]!r}")
    for name in extra_ja:
        print(f"  only in values-ja (no English string): {name} = {android_ja[name]!r}")
    if arguments.only:
        for name in only:
            print(f"  android-only: {name} = {android_en[name]!r}")
    untranslated = untranslated_built_in_names()
    print(f"{'FAIL' if untranslated else 'OK  '} built-in names Kotlin translates: {len(untranslated)} not covered")
    for function, name in untranslated:
        print(f"  {function} has no case for {name!r}")
    unused = unused_android_strings(android_en)
    print(f"{'WARN' if unused else 'OK  '} Android strings nothing uses: {len(unused)}")
    for name in unused:
        print(f"  unused: {name} = {android_en[name]!r}")
    apple_folded = {key.casefold(): key for key in apple_ja}
    drifted = [(name, android_en[name], apple_folded[android_en[name].casefold()]) for name in only
               if android_en[name].casefold() in apple_folded]
    print(f"{'WARN' if drifted else 'OK  '} Android-only texts that differ from an Apple text only in case: {len(drifted)}")
    for name, english, apple in drifted:
        print(f"  {name}: {english!r} (Apple: {apple!r})")
    windows = windows_differences(apple_ja)
    print(f"{'WARN' if windows else 'OK  '} Windows client: {len(windows)} texts differ from the Apple catalog")
    for name, english, japanese, expected in windows:
        print(f"  {name}: {english!r}\n    windows: {japanese}\n    apple:   {expected}")
    return 1 if (different or missing_ja or extra_ja or untranslated) else 0


if __name__ == "__main__":
    sys.exit(main())
