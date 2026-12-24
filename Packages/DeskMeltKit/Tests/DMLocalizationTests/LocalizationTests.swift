import Foundation
import Testing
@testable import DMLocalization

struct LocalizationTests {
    @Test func languageSelectionAndFallback() {
        #expect(L10n.text("Settings", language: "en") == "Settings")
        #expect(L10n.text("Settings", language: "ja") == "設定")
        #expect(L10n.text("Settings", language: "ja-JP") == "設定")
        #expect(L10n.text("Minimized", language: "ja") == "最小化")
        #expect(L10n.text("Restore and Open", language: "ja") == "復元して開く")
        #expect(L10n.text("Settings", language: "fr") == "Settings")
        #expect(L10n.text("Untranslated future message", language: "ja") == "Untranslated future message")
    }

    @Test func interpolatedSentencesAndPluralRules() {
        let name = "My Mac"
        #expect(L10n.text("Unlock \(name)", language: "ja") == "My Macのロックを解除")
        for count in [0, 1, 2, 12] {
            #expect(L10n.text("\(count) clients connected", language: "ja") == "\(count)台が接続中")
            let noun = count == 1 ? "client" : "clients"
            #expect(L10n.text("\(count) clients connected", language: "en") == "\(count) \(noun) connected")
        }
        for count in [1, 2, 5] {
            #expect(L10n.text("\(count) more transfers", language: "ja") == "ほか \(count) 件")
            let noun = count == 1 ? "transfer" : "transfers"
            #expect(L10n.text("\(count) more transfers", language: "en") == "\(count) more \(noun)")
        }
        let queuedName = "a.zip"
        #expect(L10n.text("Waiting to send \(queuedName)", language: "ja") == "a.zipの送信待ち")
        let attempt = 3
        #expect(L10n.text("Reconnecting (attempt \(attempt))…", language: "ja") == "再接続中（3回目）…")
        let port: UInt16 = 47800
        #expect(L10n.text("Listening on port \(String(port))", language: "ja") == "ポート47800で待ち受け中")
        let version = "0.9.0"
        let protocolVersion: UInt16 = 15
        #expect(L10n.text("Version \(version) · Protocol \(Int(protocolVersion))", language: "ja") == "バージョン 0.9.0 · プロトコル 15")
        #expect(L10n.format("target %.1f Mbps  base rtt %@  queue %@", 12.0, "2 ms", "3 ms", language: "ja")
                == "目標 12.0 Mbps  基準往復 2 ms  待機 3 ms")
    }

    @Test func translationsHaveMatchingKeysAndFormatArguments() throws {
        func strings(_ language: String) throws -> [String: String] {
            let url = try #require(L10n.bundle(for: language).url(forResource: "Localizable", withExtension: "strings"))
            return try #require(PropertyListSerialization.propertyList(from: Data(contentsOf: url), format: nil) as? [String: String])
        }
        let english = try strings("en")
        #expect(english.count > 200)
        let format = try NSRegularExpression(pattern: #"%(?:(\d+)\$)?[-+0 #]*\d*(?:\.\d+)?(ll|l|h)?([@diufgxs])"#)
        func arguments(_ value: String) -> [String] {
            format.matches(in: value, range: NSRange(value.startIndex..., in: value)).enumerated().map { offset, match in
                func group(_ index: Int) -> String {
                    Range(match.range(at: index), in: value).map { String(value[$0]) } ?? ""
                }
                return "\(Int(group(1)) ?? offset + 1):\(group(2))\(group(3))"
            }.sorted()
        }
        for language in L10n.bundle(for: nil).localizations where language != "Base" {
            let catalog = try strings(language)
            #expect(Set(english.keys) == Set(catalog.keys))
            for (key, value) in english {
                let translation = try #require(catalog[key])
                #expect(!translation.isEmpty)
                #expect(arguments(value) == arguments(translation), "\(language): format arguments for \(key)")
            }
        }
    }

    /// Every fixed sentence the Apple sources pass to `L10n.text` is a key of the English catalog. A sentence reworded in the
    /// catalog but not in the code is shown in English in every language (the tutorial's toolbar page, 2026-12-05).
    /// Sentences with interpolation are left out: their keys are printf formats.
    @Test func sourceSentencesAreCatalogKeys() throws {
        func keys(_ resource: String, _ ext: String) throws -> Set<String> {
            guard let url = L10n.bundle(for: "en").url(forResource: resource, withExtension: ext) else { return [] }
            let list = try PropertyListSerialization.propertyList(from: Data(contentsOf: url), format: nil)
            return Set((list as? [String: Any])?.keys.map { $0 } ?? [])
        }
        let catalog = try keys("Localizable", "strings").union(keys("Localizable", "stringsdict"))
        #expect(catalog.count > 200)
        // Tests/DMLocalizationTests/LocalizationTests.swift in Packages/DeskMeltKit: five levels up is the repository.
        var repository = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { repository.deleteLastPathComponent() }
        let roots = ["Packages/DeskMeltKit/Sources", "Apps/DeskMeltiOS", "Apps/DeskMeltClient", "Apps/DeskMeltServer", "Apps/DeskMeltProxy", "Apps/Shared"]
        let literal = try NSRegularExpression(pattern: #"L10n\.text\("((?:[^"\\]|\\.)*)""#)
        var missing: [String] = []
        var checked = 0
        for root in roots {
            let directory = repository.appendingPathComponent(root)
            guard let files = FileManager.default.enumerator(at: directory, includingPropertiesForKeys: nil) else { continue }
            for case let file as URL in files where file.pathExtension == "swift" {
                let source = try String(contentsOf: file, encoding: .utf8)
                for match in literal.matches(in: source, range: NSRange(source.startIndex..., in: source)) {
                    guard let range = Range(match.range(at: 1), in: source) else { continue }
                    let raw = String(source[range])
                    if raw.contains("\\(") { continue }
                    let key = raw.replacingOccurrences(of: "\\\"", with: "\"")
                        .replacingOccurrences(of: "\\n", with: "\n")
                        .replacingOccurrences(of: "\\\\", with: "\\")
                    checked += 1
                    if !catalog.contains(key) { missing.append("\(file.lastPathComponent): \(key)") }
                }
            }
        }
        #expect(checked > 300, "only \(checked) sentences found under \(repository.path)")
        #expect(missing.isEmpty, "not in the English catalog: \(missing)")
    }
}
