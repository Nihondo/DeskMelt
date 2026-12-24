import Foundation
import Testing

@Suite struct TailnetAuthorizerTests {
    @Test func aFullCacheDropsStaleEntriesFirst() {
        let now = Date(timeIntervalSince1970: 1000)
        var cache: [String: Date] = [:]
        for index in 0..<TailnetAuthorizer.keptPeers {
            cache["peer\(index)"] = index.isMultiple(of: 2) ? now.addingTimeInterval(-700) : now
        }
        TailnetAuthorizer.makeRoom(in: &cache, for: "new", lifetime: 600, now: now) { $0 }
        #expect(cache.count == TailnetAuthorizer.keptPeers / 2)
        #expect(cache.values.allSatisfy { $0 == now })
    }

    @Test func aFullCacheOfFreshEntriesDropsTheOldest() {
        let now = Date(timeIntervalSince1970: 1000)
        var cache: [String: Date] = [:]
        for index in 0..<TailnetAuthorizer.keptPeers {
            cache["peer\(index)"] = now.addingTimeInterval(Double(index) - 300)
        }
        TailnetAuthorizer.makeRoom(in: &cache, for: "new", lifetime: 600, now: now) { $0 }
        #expect(cache.count == TailnetAuthorizer.keptPeers - 1)
        #expect(cache["peer0"] == nil)
        #expect(cache["peer1"] != nil)
    }

    @Test func aKeptPeerOrARoomyCacheIsLeftAlone() {
        let now = Date(timeIntervalSince1970: 1000)
        var cache: [String: Date] = ["old": now.addingTimeInterval(-9999)]
        TailnetAuthorizer.makeRoom(in: &cache, for: "new", lifetime: 600, now: now) { $0 }
        #expect(cache.count == 1)
        for index in 1..<TailnetAuthorizer.keptPeers { cache["peer\(index)"] = now }
        TailnetAuthorizer.makeRoom(in: &cache, for: "old", lifetime: 600, now: now) { $0 }
        #expect(cache.count == TailnetAuthorizer.keptPeers)
    }
}
