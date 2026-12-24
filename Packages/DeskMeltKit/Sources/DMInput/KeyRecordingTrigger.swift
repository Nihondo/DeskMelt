import Foundation

// parity: P-key-recording-trigger
/// When the iPad's key recorder runs (G-89, `docs/plan/key-record-replay-20261212.md`): only while a test's trigger file asks for
/// it (`{"until": <Unix seconds>}`), never longer than `longest` after the trigger was first read, and another trigger is another
/// recording (`State`). The same rule as
/// the Windows and Android recorders (`dm_client_core::key_recording_trigger`), tested against
/// `Tests/Fixtures/input/key-recording-trigger.json`.
public enum KeyRecordingTrigger {
    /// No recording lasts longer than this, whatever the trigger file says (one that a test left behind stops by itself).
    public static let longest: TimeInterval = 4 * 60 * 60

    /// What reading the trigger file again means for a recorder.
    public enum Change: Equatable, Sendable {
        case same
        /// A recording starts: a trigger came, or another trigger took the place of the last one. Its first key gets a context
        /// line again.
        case started
        /// The recording ended: the trigger went, another one stops it, or its end came.
        case stopped
    }

    /// What a recorder knows of its trigger file between two readings. The end is fixed when a trigger is first read: reading
    /// the same text again does not move it, so a trigger left behind stops after `longest` and stays stopped until another one
    /// (another text) comes.
    public struct State: Equatable, Sendable {
        /// The trigger file's text at the last reading (nil when there was no file).
        public private(set) var text: String?
        /// Until when that trigger asked to record (Unix seconds), as it was when first read.
        public private(set) var until: TimeInterval?
        /// Recording at the last reading.
        private var isOn = false

        public init() {}

        /// The trigger file read again at `now` (`text`, nil when there is none): what that changes.
        public mutating func read(_ text: String?, now: TimeInterval) -> Change {
            if text != self.text {
                self.text = text
                until = text.flatMap { KeyRecordingTrigger.recordingUntil(trigger: $0, now: now) }
                if until != nil {
                    isOn = true
                    return .started
                }
            }
            let wasOn = isOn
            isOn = isRecording(now: now)
            guard wasOn, !isOn else { return .same }
            // Its end has come: this trigger never records again, even when the clock goes back (review
            // 2b84075..88e8c73, Codex R1). Another text starts another recording.
            until = nil
            return .stopped
        }

        /// Whether keys are recorded at `now`.
        public func isRecording(now: TimeInterval) -> Bool {
            until.map { now < $0 } ?? false
        }
    }

    /// Until when the trigger file's text asks the client to record (Unix seconds): its `until`, but no later than `longest` after
    /// `now`; nil when the text says nothing usable or the time has passed.
    public static func recordingUntil(trigger: String, now: TimeInterval) -> TimeInterval? {
        guard let data = trigger.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let number = object["until"] as? NSNumber, !Self.isBoolean(number),
              let until = UInt64(exactly: number.doubleValue) else { return nil }
        let end = TimeInterval(until)
        return end > now ? min(end, now + longest) : nil
    }

    private static func isBoolean(_ number: NSNumber) -> Bool {
        CFGetTypeID(number) == CFBooleanGetTypeID()
    }
}
