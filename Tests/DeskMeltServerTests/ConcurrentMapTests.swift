import XCTest

/// `concurrentMap`, which lets the window list ask every app for its minimized windows at once.
final class ConcurrentMapTests: XCTestCase {
    func testTheResultsAreInTheOrderOfTheItems() async {
        let items = Array(0..<200)
        let results = await concurrentMap(items) { $0 * 2 }
        XCTAssertEqual(results, items.map { $0 * 2 })
    }

    func testNoItemsGiveNoResults() async {
        let results = await concurrentMap([Int]()) { $0 }
        XCTAssertEqual(results, [])
    }

    func testItemsThatWaitDoSoAtTheSameTime() async throws {
        try XCTSkipIf(ProcessInfo.processInfo.activeProcessorCount < 4, "needs cores to overlap the waits")
        let items = Array(0..<8)
        let started = ContinuousClock.now
        let results = await concurrentMap(items) { item -> Int in
            usleep(100_000)
            return item
        }
        let elapsed = ContinuousClock.now - started
        XCTAssertEqual(results, items)
        // One after the other these would take 0.8 s.
        XCTAssertLessThan(elapsed, .milliseconds(500))
    }
}
