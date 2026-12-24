import Foundation
import Security

// parity: P-one-time-pairing-code
/// The six-digit code a server shows while its "Pair with Code" display is open (G-94). A client that sends it in
/// `hello` instead of the pairing code is let in once and gets the pairing code in `helloAck`, which it keeps.
///
/// One value is one display: the server makes it when the display opens and drops it when the display closes, so a
/// code shown no more passes no more. Times are seconds on any clock that only goes forward.
public struct OneTimePairingCode: Sendable, Equatable {
    public enum Outcome: String, Sendable {
        case accepted, wrong, expired, tooManyAttempts, notShown
    }

    /// A code is replaced by a new one every minute.
    public static let lifetime: Double = 60
    /// A code still passes this long after it was replaced, so one typed in its last seconds is not refused.
    public static let grace: Double = 10
    /// Wrong tries per display; the last one locks it until a new display is opened.
    public static let maxFailures = 5
    /// A display left open closes after five minutes.
    public static let maxOpen: Double = 300

    public private(set) var code: String
    public private(set) var issuedAt: Double
    public let openedAt: Double
    public private(set) var failures = 0
    public private(set) var isUsed = false
    private var previous: String?
    private var previousUntil: Double = 0

    public init(code: String, now: Double) {
        self.code = code
        issuedAt = now
        openedAt = now
    }

    public init(now: Double) {
        self.init(code: Self.generate(), now: now)
    }

    public var isLocked: Bool { failures >= Self.maxFailures }

    /// Whether a `hello`'s code is meant as a six-digit code rather than the pairing code (16 characters).
    public static func isShortCode(_ candidate: String) -> Bool {
        let normalized = PairingCode.normalized(candidate)
        return normalized.count == 6 && normalized.unicodeScalars.allSatisfy { ("0"..."9").contains($0) }
    }

    /// Compares in constant time. A code that passes is used up; a wrong one counts towards the lock.
    public mutating func check(_ candidate: String, now: Double) -> Outcome {
        if isUsed { return .notShown }
        if isLocked { return .tooManyAttempts }
        if isOpenTooLong(now: now) { return .expired }
        let isCurrent = PairingCode.matches(candidate, code)
        let isPrevious = previous.map { PairingCode.matches(candidate, $0) } ?? false
        if isCurrent || isPrevious {
            let until = isCurrent ? issuedAt + Self.lifetime + Self.grace : previousUntil
            guard now < until else { return .expired }
            isUsed = true
            return .accepted
        }
        failures += 1
        return isLocked ? .tooManyAttempts : .wrong
    }

    /// Replaces the code once its minute is over, keeping the minute boundaries of the display. Returns whether it did.
    @discardableResult
    public mutating func renewIfDue(now: Double, makeCode: () -> String = OneTimePairingCode.generate) -> Bool {
        guard !isUsed, !isLocked else { return false }
        let elapsed = now - issuedAt
        guard elapsed >= Self.lifetime else { return false }
        previous = code
        previousUntil = issuedAt + Self.lifetime + Self.grace
        issuedAt += (elapsed / Self.lifetime).rounded(.down) * Self.lifetime
        code = makeCode()
        return true
    }

    /// Seconds until the code is replaced.
    public func remaining(now: Double) -> Double {
        max(0, issuedAt + Self.lifetime - now)
    }

    public func isOpenTooLong(now: Double) -> Bool {
        now >= openedAt + Self.maxOpen
    }

    /// Six random digits.
    public static func generate() -> String {
        while true {
            var value: UInt32 = 0
            let status = withUnsafeMutableBytes(of: &value) { SecRandomCopyBytes(kSecRandomDefault, $0.count, $0.baseAddress!) }
            precondition(status == errSecSuccess, "SecRandomCopyBytes failed")
            if let code = fromRandom(value) { return code }
        }
    }

    /// Six digits from a random number, or nil to draw again: values from 4,294,000,000 up would make the low codes
    /// more likely than the others.
    static func fromRandom(_ value: UInt32) -> String? {
        guard value < 4_294_000_000 else { return nil }
        let digits = String(value % 1_000_000)
        return String(repeating: "0", count: 6 - digits.count) + digits
    }
}
