#if DEBUG
import DMInput
import Foundation

/// Records the hardware keys of the remote windows for the replay tests (G-89 Phase 4, `docs/plan/key-record-replay-20261212.md`),
/// in a Debug build only and only while a test asks for it: the test puts the trigger file `Library/key-record.json`
/// (`{"until": <Unix seconds>}`) into the app's container with `devicectl device copy to`, and the recorder writes
/// `IPadKeyRecording.Line`s to `Library/key-record.jsonl` until then (never longer than `KeyRecordingTrigger.longest`). A new
/// trigger starts a new file (devicectl cannot remove one); the test stops the recorder with a trigger whose end has passed and
/// empties the file after it has copied it. Nothing about the keys is logged.
@MainActor
final class HardwareKeyRecorder {
    static let shared = HardwareKeyRecorder()

    private static let triggerName = "key-record.json"
    private static let recordName = "key-record.jsonl"
    /// The trigger file is read again at most this often (on a key).
    private static let checkEvery: TimeInterval = 1

    private let directory = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
    private var checkedAt: TimeInterval?
    /// The trigger file as last read: its end is fixed when it is first read, and another text is another recording.
    private var trigger = KeyRecordingTrigger.State()
    private var starts = 0
    /// The recording and the context of the last context line.
    private var written: (start: Int, context: IPadKeyRecording.Context)?
    /// The time of the last line: a press's `timestamp` (when the hardware made it) can come before the time a repeat was
    /// written with (when the timer fired), and a recording's times must not go back (`IPadKeyRecording.read`).
    private var lastTime: Int64?
    private var file: FileHandle?

    /// Which recording the keys go to now, nil when they are not recorded.
    private func recording() -> Int? {
        let now = ProcessInfo.processInfo.systemUptime
        if checkedAt.map({ now - $0 >= Self.checkEvery }) ?? true {
            checkedAt = now
            // A file that cannot be read now changes nothing: a passing error must not stop a recording, nor give the same
            // trigger a new end when it is read again (review 2b84075..88e8c73, Codex R1).
            if let text = Self.readTrigger(directory.appending(path: Self.triggerName)) {
                switch trigger.read(text, now: Date().timeIntervalSince1970) {
                case .started:
                    starts += 1
                    startFile()
                case .stopped:
                    try? file?.close()
                    file = nil
                case .same:
                    break
                }
            }
        }
        guard trigger.isRecording(now: Date().timeIntervalSince1970) else { return nil }
        return starts
    }

    /// The trigger file: `.some(text)`, `.some(nil)` when there is none, nil when it could not be read now.
    private static func readTrigger(_ url: URL) -> String?? {
        do {
            return .some(try String(contentsOf: url, encoding: .utf8))
        } catch CocoaError.fileReadNoSuchFile, CocoaError.fileNoSuchFile {
            return .some(nil)
        } catch {
            return nil
        }
    }

    private func startFile() {
        try? file?.close()
        let url = directory.appending(path: Self.recordName)
        FileManager.default.createFile(atPath: url.path, contents: nil)
        file = try? FileHandle(forWritingTo: url)
        written = nil
        lastTime = nil
    }

    /// The context before an input is handled, when the keys are recorded (nil otherwise): the replay starts from it.
    func context(of keyboard: HardwareKeyboard) -> IPadKeyRecording.Context? {
        guard recording() != nil else { return nil }
        return keyboard.recordingContext
    }

    /// Writes an input and what became of it (`context` is what `context(of:)` gave before it was handled).
    func record(_ input: HardwareKeyInput, outcome: HardwareKeyRouter.Outcome, at uptime: TimeInterval, context: IPadKeyRecording.Context?) {
        guard let context, let start = recording(), let file else { return }
        let time = max(Int64((uptime * 1000).rounded()), lastTime ?? .min)
        lastTime = time
        var lines: [IPadKeyRecording.Line] = []
        if written?.start != start || written?.context != context {
            lines.append(.context(time: time, context))
            written = (start, context)
        }
        lines.append(.event(time: time, input, IPadKeyRecording.Did(outcome)))
        try? file.write(contentsOf: Data(lines.map { $0.text() + "\n" }.joined().utf8))
    }
}
#endif
