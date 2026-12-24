// DeskMelt Key Probe (G-70): a text window for tests that records every key and every piece of text it gets, so that what a
// real keyboard did through a client and a server can be read back without TextEdit's own changes to the text. The windows
// of the Windows probe (KeyProbe.cs) write the same files; the contract is in docs/ref/keyprobe.md.
//
//   KeyProbe --out DIR --title TITLE [--deadline SECONDS]   (plus -NSAutomatic… NO arguments: the typing aids stay off)
//
// DIR gets ready.json (once the window is up), events.jsonl (one JSON per line, `seq` counts up), status.json (rewritten
// about every 150 ms) and done.json (at the end). Commands are files cmd-0001.json, cmd-0002.json … in DIR: {"cmd": "clear"},
// {"cmd": "source", "mode": "abc" | "japanese"}, {"cmd": "stop"}; status.json's `ack` says which one was done last.
import AppKit
import Carbon
import Foundation

// MARK: - Files

final class Recorder {
    let directory: URL
    private let started = Date()
    private var seq = 0
    private let events: FileHandle

    init(directory: URL) throws {
        self.directory = directory
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let url = directory.appendingPathComponent("events.jsonl")
        FileManager.default.createFile(atPath: url.path, contents: nil)
        events = try FileHandle(forWritingTo: url)
    }

    var elapsedMs: Int { Int(Date().timeIntervalSince(started) * 1000) }

    func event(_ kind: String, _ fields: [String: Any] = [:]) {
        seq += 1
        var line = fields
        line["kind"] = kind
        line["seq"] = seq
        line["t_ms"] = elapsedMs
        guard let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys]) else { return }
        events.write(data)
        events.write(Data("\n".utf8))
    }

    /// Written whole to a temporary file and moved into place, so a reader never sees half of it.
    func write(_ name: String, _ object: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        try? data.write(to: directory.appendingPathComponent(name), options: .atomic)
    }
}

// MARK: - Input sources

enum Source {
    static func current() -> (id: String, mode: String) {
        guard let unmanaged = TISCopyCurrentKeyboardInputSource() else { return ("", "unknown") }
        let source = unmanaged.takeRetainedValue()
        let id = property(source, kTISPropertyInputSourceID) ?? ""
        let modeID = property(source, kTISPropertyInputModeID) ?? ""
        return (id, mode(id: id, modeID: modeID))
    }

    /// "japanese" for the Japanese input method, "abc" for the ABC layout, the id for anything else.
    static func mode(id: String, modeID: String) -> String {
        if id.contains("Kotoeri") || id.contains("Japanese") || modeID.contains("Japanese") { return "japanese" }
        if id == "com.apple.keylayout.ABC" { return "abc" }
        return id
    }

    static func property(_ source: TISInputSource, _ key: CFString) -> String? {
        guard let raw = TISGetInputSourceProperty(source, key) else { return nil }
        return Unmanaged<CFString>.fromOpaque(raw).takeUnretainedValue() as String
    }

    /// The enabled input sources that can be selected, as (id, mode).
    static func enabled() -> [(source: TISInputSource, id: String, mode: String)] {
        guard let list = TISCreateInputSourceList(nil, false)?.takeRetainedValue() as? [TISInputSource] else { return [] }
        return list.compactMap { source in
            guard let id = property(source, kTISPropertyInputSourceID) else { return nil }
            let modeID = property(source, kTISPropertyInputModeID) ?? ""
            return (source, id, mode(id: id, modeID: modeID))
        }
    }

    @discardableResult
    static func select(mode wanted: String) -> Bool {
        guard let found = enabled().first(where: { $0.mode == wanted && (wanted != "japanese" || $0.id.contains("Kotoeri")) }) else { return false }
        return TISSelectInputSource(found.source) == noErr
    }
}

// MARK: - The text view

func modifierNames(_ flags: NSEvent.ModifierFlags) -> [String] {
    var names: [String] = []
    if flags.contains(.shift) { names.append("shift") }
    if flags.contains(.control) { names.append("ctrl") }
    if flags.contains(.option) { names.append("alt") }
    if flags.contains(.command) { names.append("meta") }
    if flags.contains(.capsLock) { names.append("caps") }
    if flags.contains(.function) { names.append("fn") }
    return names
}

final class ProbeTextView: NSTextView {
    var recorder: Recorder?

    override func insertText(_ string: Any, replacementRange: NSRange) {
        recorder?.event("text", ["text": plain(string), "marked": false])
        super.insertText(string, replacementRange: replacementRange)
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        recorder?.event("composition", ["text": plain(string)])
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
    }

    override func unmarkText() {
        recorder?.event("composition", ["text": ""])
        super.unmarkText()
    }

    private func plain(_ value: Any) -> String {
        if let attributed = value as? NSAttributedString { return attributed.string }
        return value as? String ?? ""
    }
}

// MARK: - The app

final class Probe: NSObject, NSApplicationDelegate {
    let recorder: Recorder
    let title: String
    let deadline: TimeInterval?
    var window: NSWindow!
    var textView: ProbeTextView!
    var lastAck = 0
    var lastSource = ""
    var monitor: Any?

    init(recorder: Recorder, title: String, deadline: TimeInterval?) {
        self.recorder = recorder
        self.title = title
        self.deadline = deadline
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        installMenu()
        let scroll = NSTextView.scrollableTextView()
        guard let view = scroll.documentView as? NSTextView else { NSApp.terminate(nil); return }
        // The same class with the recording on top: undo, marked text and the Edit commands are the system's.
        let probeView = ProbeTextView(frame: view.frame, textContainer: view.textContainer)
        probeView.recorder = recorder
        probeView.autoresizingMask = view.autoresizingMask
        scroll.documentView = probeView
        textView = probeView
        configure(textView)

        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 360), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.title = title
        window.isReleasedWhenClosed = false
        window.contentView = scroll
        window.center()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(textView)
        NSApp.activate(ignoringOtherApps: false)

        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
            self?.record(event)
            return event
        }
        NotificationCenter.default.addObserver(forName: NSText.didChangeNotification, object: textView, queue: .main) { [weak self] _ in
            guard let self else { return }
            self.recorder.event("change", ["text": self.textView.string])
        }
        DistributedNotificationCenter.default().addObserver(forName: Notification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String), object: nil, queue: .main) { [weak self] _ in
            self?.noteSource()
        }
        lastSource = Source.current().id
        recorder.write("ready.json", readyInfo())
        Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { [weak self] _ in self?.tick() }
        if let deadline {
            Timer.scheduledTimer(withTimeInterval: deadline, repeats: false) { _ in NSApp.terminate(nil) }
        }
        tick()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        recorder.write("done.json", ["t_ms": recorder.elapsedMs, "ack": lastAck])
    }

    // The typing aids are switched off on the view itself (the arguments of the launch do the global ones).
    func configure(_ view: NSTextView) {
        view.isRichText = false
        view.allowsUndo = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.isGrammarCheckingEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.isAutomaticDataDetectionEnabled = false
        view.isAutomaticTextCompletionEnabled = false
        view.smartInsertDeleteEnabled = false
        view.font = NSFont.monospacedSystemFont(ofSize: 15, weight: .regular)
        if #available(macOS 14.0, *) { view.inlinePredictionType = .no }
        if #available(macOS 15.0, *) { view.writingToolsBehavior = .none }
    }

    func readyInfo() -> [String: Any] {
        var aids: [String: Any] = [
            "quote": textView.isAutomaticQuoteSubstitutionEnabled,
            "dash": textView.isAutomaticDashSubstitutionEnabled,
            "replacement": textView.isAutomaticTextReplacementEnabled,
            "spelling": textView.isAutomaticSpellingCorrectionEnabled,
            "spellcheck": textView.isContinuousSpellCheckingEnabled,
            "grammar": textView.isGrammarCheckingEnabled,
            "links": textView.isAutomaticLinkDetectionEnabled,
            "data": textView.isAutomaticDataDetectionEnabled,
            "completion": textView.isAutomaticTextCompletionEnabled,
            "smartInsertDelete": textView.smartInsertDeleteEnabled,
        ]
        if #available(macOS 14.0, *) { aids["inlinePredictionOff"] = textView.inlinePredictionType == .no }
        let defaults = UserDefaults.standard
        let globals = ["NSAutomaticCapitalizationEnabled", "NSAutomaticPeriodSubstitutionEnabled", "NSAutomaticSpellingCorrectionEnabled",
                       "NSAutomaticQuoteSubstitutionEnabled", "NSAutomaticDashSubstitutionEnabled", "NSAutomaticTextCompletionEnabled",
                       "NSAutomaticInlinePredictionEnabled"]
        var global: [String: Bool] = [:]
        for key in globals { global[key] = defaults.bool(forKey: key) }
        let sources = Source.enabled().map { ["id": $0.id, "mode": $0.mode] }
        return [
            "platform": "macos",
            "pid": ProcessInfo.processInfo.processIdentifier,
            "title": title,
            "windowNumber": window.windowNumber,
            "undo": textView.allowsUndo,
            "richText": textView.isRichText,
            "typingAids": aids,
            "globalDefaults": global,
            "sources": sources,
            "source": ["id": Source.current().id, "mode": Source.current().mode],
        ]
    }

    func record(_ event: NSEvent) {
        var fields: [String: Any] = ["keyCode": Int(event.keyCode), "mods": modifierNames(event.modifierFlags)]
        switch event.type {
        case .keyDown, .keyUp:
            fields["phase"] = event.type == .keyDown ? "down" : "up"
            fields["chars"] = event.characters ?? ""
            fields["charsNoMods"] = event.charactersIgnoringModifiers ?? ""
            if event.type == .keyDown { fields["repeat"] = event.isARepeat }
        default:
            fields["phase"] = "mods"
        }
        if let cg = event.cgEvent {
            fields["keyboardType"] = Int(cg.getIntegerValueField(.keyboardEventKeyboardType))
            // Who posted the event (G-88): the process of a synthetic event (DeskMeltServer), 0 for the hardware / the system.
            fields["sourcePID"] = Int(cg.getIntegerValueField(.eventSourceUnixProcessID))
            fields["sourceStateID"] = Int(cg.getIntegerValueField(.eventSourceStateID))
        }
        recorder.event("key", fields)
    }

    func noteSource() {
        let now = Source.current()
        guard now.id != lastSource else { return }
        lastSource = now.id
        recorder.event("source", ["id": now.id, "mode": now.mode])
    }

    func tick() {
        noteSource()
        processCommands()
        let selection = textView.selectedRange()
        let source = Source.current()
        recorder.write("status.json", [
            "text": textView.string,
            "selection": ["location": selection.location, "length": selection.length],
            "composition": textView.hasMarkedText() ? (textView.string as NSString).substring(with: textView.markedRange()) : "",
            "source": ["id": source.id, "mode": source.mode],
            "mods": modifierNames(NSEvent.modifierFlags.intersection([.shift, .control, .option, .command])),
            "focused": window.isKeyWindow && NSApp.isActive,
            "ack": lastAck,
            "t_ms": recorder.elapsedMs,
        ])
    }

    // MARK: Commands

    func processCommands() {
        let names = ((try? FileManager.default.contentsOfDirectory(atPath: recorder.directory.path)) ?? [])
            .filter { $0.hasPrefix("cmd-") && $0.hasSuffix(".json") }
            .sorted()
        for name in names {
            guard let number = Int(name.dropFirst(4).dropLast(5)), number > lastAck else { continue }
            let url = recorder.directory.appendingPathComponent(name)
            guard let data = try? Data(contentsOf: url), let command = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { continue }
            run(command)
            lastAck = number
            recorder.event("ack", ["n": number, "cmd": command["cmd"] as? String ?? ""])
        }
    }

    func run(_ command: [String: Any]) {
        switch command["cmd"] as? String {
        case "clear":
            textView.string = ""
            textView.undoManager?.removeAllActions()
            textView.setSelectedRange(NSRange(location: 0, length: 0))
            window.makeFirstResponder(textView)
        case "source":
            Source.select(mode: command["mode"] as? String ?? "abc")
        case "stop":
            NSApp.terminate(nil)
        default:
            break
        }
    }

    // MARK: Menu (⌘A, ⌘C, ⌘V, ⌘Z need the Edit menu's key equivalents)

    func installMenu() {
        let main = NSMenu()
        let appItem = NSMenuItem()
        main.addItem(appItem)
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Quit DeskMelt Key Probe", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu

        let editItem = NSMenuItem()
        main.addItem(editItem)
        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        let redo = edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.command, .shift]
        edit.addItem(NSMenuItem.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = edit
        NSApp.mainMenu = main
    }
}

// MARK: - Start

var out: String?
var title = "DM-KEYPROBE"
var deadline: TimeInterval?
var arguments = CommandLine.arguments.dropFirst().makeIterator()
while let argument = arguments.next() {
    switch argument {
    case "--out": out = arguments.next()
    case "--title": title = arguments.next() ?? title
    case "--deadline": deadline = arguments.next().flatMap(TimeInterval.init)
    default: break   // -NSAutomatic… NO pairs: AppKit reads them as the argument domain
    }
}
guard let out else {
    FileHandle.standardError.write(Data("usage: KeyProbe --out DIR --title TITLE [--deadline SECONDS]\n".utf8))
    exit(2)
}
guard let recorder = try? Recorder(directory: URL(fileURLWithPath: out)) else { exit(1) }
let app = NSApplication.shared
let probe = Probe(recorder: recorder, title: title, deadline: deadline)
app.delegate = probe
app.setActivationPolicy(.regular)
app.run()
