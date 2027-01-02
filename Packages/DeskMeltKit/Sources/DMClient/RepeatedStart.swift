/// A start that may be ignored without a word, asked for again until it happened (`end`) or was asked for often enough: Picture
/// in Picture of the window on the stage (I-76).
@MainActor
public final class RepeatedStart {
    private let attempts: Int
    private let interval: Duration
    private var task: Task<Void, Never>?

    public init(attempts: Int, interval: Duration) {
        self.attempts = attempts
        self.interval = interval
    }

    public var isWaiting: Bool { task != nil }

    /// Takes the place of a start that is still waiting. `attempt` gets its number, from 1.
    public func begin(attempt: @escaping @MainActor (Int) -> Void, gaveUp: @escaping @MainActor () -> Void) {
        task?.cancel()
        task = Task { [weak self, attempts, interval] in
            for number in 1...attempts {
                // One that was ended, also when another has begun since, asks for nothing more and ends nothing.
                guard !Task.isCancelled else { return }
                attempt(number)
                try? await Task.sleep(for: interval)
            }
            guard !Task.isCancelled else { return }
            self?.task = nil
            gaveUp()
        }
    }

    /// It happened, or is not wanted any more.
    public func end() {
        task?.cancel()
        task = nil
    }
}
