import DMClient
import Testing

/// The review ba6c972..1a6a7df (codex R2, agy R4).
@MainActor
@Suite struct RepeatedStartTests {
    private func wait(until isDone: () -> Bool) async throws {
        for _ in 0..<300 where !isDone() { try await Task.sleep(for: .milliseconds(10)) }
        #expect(isDone())
    }

    @Test func asksUntilItGivesUp() async throws {
        let start = RepeatedStart(attempts: 3, interval: .milliseconds(5))
        var attempts: [Int] = [], ends = 0
        start.begin { attempts.append($0) } gaveUp: { ends += 1 }
        #expect(start.isWaiting)
        try await wait { ends == 1 }
        #expect(attempts == [1, 2, 3])
        #expect(!start.isWaiting)
    }

    /// The window it was asked for left the stage: nothing is asked for in the next one's name.
    @Test func asksNoMoreOnceItEnded() async throws {
        let start = RepeatedStart(attempts: 1000, interval: .milliseconds(5))
        var attempts = 0, ends = 0
        start.begin { _ in attempts += 1 } gaveUp: { ends += 1 }
        try await wait { attempts >= 2 }
        start.end()
        #expect(!start.isWaiting)
        let atEnd = attempts
        try await Task.sleep(for: .milliseconds(60))
        #expect(attempts == atEnd)
        #expect(ends == 0)
    }

    /// Asked for again at once, for another window: the one before does not go on with it, nor end it.
    @Test func theOneBeforeLeavesTheNextAlone() async throws {
        let start = RepeatedStart(attempts: 20, interval: .milliseconds(5))
        var first = 0, firstEnds = 0, second: [Int] = [], secondEnds = 0
        start.begin { _ in first += 1 } gaveUp: { firstEnds += 1 }
        try await wait { first >= 2 }
        start.end()
        let atEnd = first
        start.begin { second.append($0) } gaveUp: { secondEnds += 1 }
        try await wait { secondEnds == 1 }
        #expect(second == Array(1...20))
        #expect(first == atEnd)
        #expect(firstEnds == 0)
    }
}
