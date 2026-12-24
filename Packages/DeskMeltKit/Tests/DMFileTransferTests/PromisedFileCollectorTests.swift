import Foundation
import Testing
@testable import DMFileTransfer

@Suite struct PromisedFileCollectorTests {
    private func url(_ name: String) -> URL { URL(fileURLWithPath: "/tmp/\(name)") }

    @Test func oneReceiverOneFile() {
        let collector = PromisedFileCollector()
        #expect(collector.record(url("a"), expected: 1) == [url("a")])
    }

    @Test func severalReceiversFinishWithTheLastReport() {
        let collector = PromisedFileCollector()
        #expect(collector.record(url("a"), expected: 2) == nil)
        #expect(collector.record(url("b"), expected: 2) == [url("a"), url("b")])
    }

    @Test func oneReceiverThatReportsSeveralFilesFinishesOnce() {
        // The legacy format: `fileNames` shows two names once the first file is reported.
        let collector = PromisedFileCollector()
        #expect(collector.record(url("a"), expected: 2) == nil)
        #expect(collector.record(url("b"), expected: 2) == [url("a"), url("b")])
        // More than announced: no second completion.
        #expect(collector.record(url("c"), expected: 2) == nil)
    }

    @Test func aReportBeforeTheNamesAreKnownDoesNotFinishEarly() {
        let collector = PromisedFileCollector()
        // Expected 1 while the names were still empty would finish with one file; with the real count it does not.
        #expect(collector.record(url("a"), expected: 3) == nil)
        #expect(collector.record(url("b"), expected: 3) == nil)
        #expect(collector.record(nil, expected: 3) == [url("a"), url("b")])
    }

    @Test func failuresStillCountButAreNotCollected() {
        let collector = PromisedFileCollector()
        #expect(collector.record(nil, expected: 1) == [])
    }
}
