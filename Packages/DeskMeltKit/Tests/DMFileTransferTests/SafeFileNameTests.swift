import DMProtocol
import Foundation
import Testing
@testable import DMFileTransfer

@Suite struct SafeFileNameTests {
    @Test(arguments: ["", "/etc/passwd", "a/../b", "..", "a//b", "a/./b", "a\\b", "a/\0", "a/"])
    func refusesUnsafePaths(_ path: String) {
        #expect(SafeFileName.components(of: path) == nil)
    }

    @Test func acceptsNormalPathsAndNormalizesUnicode() {
        #expect(SafeFileName.components(of: "資料/メモ.txt") == ["資料", "メモ.txt"])
        // "が" typed as か + dakuten is stored precomposed.
        #expect(SafeFileName.components(of: "か\u{3099}") == ["\u{304C}"])
    }

    @Test func refusesTooDeepPaths() {
        let path = Array(repeating: "a", count: FileOffer.maxPathComponents + 1).joined(separator: "/")
        #expect(SafeFileName.components(of: path) == nil)
    }

    @Test(arguments: [
        ("x", ["dir", "link"], true), ("sub/x", ["dir", "link"], true), ("../x", ["dir", "link"], false),
        ("/etc", ["dir", "link"], false), ("x", ["link"], false), ("../x", ["a", "b", "link"], true),
        ("../../x", ["a", "b", "link"], false), ("", ["dir", "link"], false),
    ])
    func linksStayInsideTheTree(target: String, path: [String], isSafe: Bool) {
        #expect(SafeFileName.isSafeLink(target: target, at: path) == isSafe)
    }

    private func offer(_ items: [FileItem]) -> FileOffer {
        FileOffer(transferID: 1, items: items, totalBytes: items.filter(\.isFile).reduce(0) { $0 + $1.size }, purpose: .save)
    }

    @Test func validatesAWellFormedOffer() throws {
        let parts = try SafeFileName.validate(offer([
            FileItem(relativePath: "d", kind: .directory), FileItem(relativePath: "d/f", kind: .file, size: 3),
            FileItem(relativePath: "d/l", kind: .symlink(target: "f")),
        ]))
        #expect(parts == [["d"], ["d", "f"], ["d", "l"]])
    }

    @Test func refusesDuplicatesIncludingCaseFolding() {
        #expect(throws: SafeFileName.Failure.duplicate("A")) {
            try SafeFileName.validate(offer([FileItem(relativePath: "a", kind: .directory), FileItem(relativePath: "A", kind: .directory)]))
        }
    }

    @Test func refusesWrongTotals() {
        var wrong = offer([FileItem(relativePath: "f", kind: .file, size: 3)])
        wrong.totalBytes = 4
        #expect(throws: SafeFileName.Failure.sizeMismatch) { try SafeFileName.validate(wrong) }
        wrong.items = [FileItem(relativePath: "f", kind: .file, size: .max), FileItem(relativePath: "g", kind: .file, size: 2)]
        #expect(throws: SafeFileName.Failure.sizeMismatch) { try SafeFileName.validate(wrong) }
    }

    @Test func refusesLinksChainedOutOfTheTree() {
        // a/b/l1 -> a, a/l2 -> "b/l1/.." (really the folder above a), and a file written through l1.
        let folders = [FileItem(relativePath: "a", kind: .directory), FileItem(relativePath: "a/b", kind: .directory)]
        let l1 = FileItem(relativePath: "a/b/l1", kind: .symlink(target: ".."))
        let l2 = FileItem(relativePath: "a/l2", kind: .symlink(target: "b/l1/.."))
        #expect(throws: SafeFileName.Failure.unsafeLink("a/l2")) { try SafeFileName.validate(offer(folders + [l1, l2])) }
        #expect(throws: SafeFileName.Failure.unsafePath("a/b/l1/x")) {
            try SafeFileName.validate(offer(folders + [l1, FileItem(relativePath: "a/b/l1/x", kind: .file, size: 1)]))
        }
        #expect(throws: SafeFileName.Failure.unsafePath("a/l2/x")) {
            try SafeFileName.validate(offer(folders + [FileItem(relativePath: "a/l2", kind: .symlink(target: "b")),
                                                      FileItem(relativePath: "a/l2/x", kind: .directory)]))
        }
        // A link to a link is harmless: each hop stays inside.
        #expect(throws: Never.self) {
            try SafeFileName.validate(offer(folders + [l1, FileItem(relativePath: "a/l3", kind: .symlink(target: "b/l1"))]))
        }
        // Loops are refused: they lead nowhere.
        #expect(throws: SafeFileName.Failure.unsafeLink("a/x")) {
            try SafeFileName.validate(offer(folders + [FileItem(relativePath: "a/x", kind: .symlink(target: "y")),
                                                      FileItem(relativePath: "a/y", kind: .symlink(target: "x"))]))
        }
    }

    @Test func acceptsTheLinksOfAFramework() throws {
        // Versions/Current -> A and Resources -> Versions/Current/Resources: the second goes through the first.
        let items = [
            FileItem(relativePath: "App.app", kind: .directory), FileItem(relativePath: "App.app/Contents", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Versions", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Versions/A", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Versions/A/Resources", kind: .directory),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Versions/A/F", kind: .file, size: 4),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Versions/Current", kind: .symlink(target: "A")),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/Resources", kind: .symlink(target: "Versions/Current/Resources")),
            FileItem(relativePath: "App.app/Contents/Frameworks/F.framework/F", kind: .symlink(target: "Versions/Current/F")),
        ]
        _ = try SafeFileName.validate(offer(items))
    }

    @Test func refusesEscapingLinksAndEmptyPaths() {
        #expect(throws: SafeFileName.Failure.unsafeLink("d/l")) {
            try SafeFileName.validate(offer([FileItem(relativePath: "d", kind: .directory),
                                             FileItem(relativePath: "d/l", kind: .symlink(target: "../../x"))]))
        }
        #expect(throws: SafeFileName.Failure.emptyPath) {
            try SafeFileName.validate(offer([FileItem(relativePath: "", kind: .directory)]))
        }
        #expect(throws: SafeFileName.Failure.unsafePath("../x")) {
            try SafeFileName.validate(offer([FileItem(relativePath: "../x", kind: .directory)]))
        }
    }
}

@Suite struct TransferWindowTests {
    @Test func growsFastUntilTheRoundTripGrows() {
        var window = TransferWindow()
        let start = window.limit
        window.acknowledged(bytes: 256 << 10, roundTrip: 0.020, now: 1)
        #expect(window.limit == start + (256 << 10))
        window.acknowledged(bytes: 256 << 10, roundTrip: 0.025, now: 1.1)
        #expect(window.limit == start + (512 << 10))
    }

    @Test func halvesWhenDataQueuesButOnlyOncePerRoundTrip() {
        var window = TransferWindow(limit: 4 << 20)
        window.acknowledged(bytes: 1, roundTrip: 0.020, now: 1)
        let before = window.limit
        window.acknowledged(bytes: 1, roundTrip: 0.080, now: 2)
        #expect(window.limit == before / 2)
        window.acknowledged(bytes: 1, roundTrip: 0.080, now: 2.01) // a stale acknowledgement of the same queue
        #expect(window.limit == before / 2)
        window.acknowledged(bytes: 1, roundTrip: 0.080, now: 2.2)
        #expect(window.limit == before / 4)
    }

    @Test func growsSlowlyAfterAFirstDecrease() {
        var window = TransferWindow(limit: 1 << 20)
        window.acknowledged(bytes: 1, roundTrip: 0.020, now: 1)
        window.acknowledged(bytes: 1, roundTrip: 0.100, now: 2)
        let after = window.limit
        window.acknowledged(bytes: 256 << 10, roundTrip: 0.020, now: 3)
        #expect(window.limit == after + TransferWindow.chunkSize)
    }

    @Test func staysWithinItsBounds() {
        var window = TransferWindow(limit: 1)
        #expect(window.limit == TransferWindow.minimumLimit)
        window = TransferWindow(limit: .max)
        #expect(window.limit == TransferWindow.maximumLimit)
        window.acknowledged(bytes: 1 << 20, roundTrip: 0.01, now: 1)
        #expect(window.limit == TransferWindow.maximumLimit)
        #expect(window.allows(inFlight: 0))
        #expect(!window.allows(inFlight: TransferWindow.maximumLimit))
    }
}
