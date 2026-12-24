import Testing
@testable import DMClient

@Suite struct ServerColorTests {
    @Test func usesStableFNV1aIndices() {
        // Fixed vectors catch changes to the hash algorithm or palette size across launches.
        #expect(ServerColor.index(for: "") == 5)
        #expect(ServerColor.index(for: "imac:47800") == 4)
        for host in ["localhost:1", "imac:47800", "m4.tailnet.ts.net:47800", "100.64.1.2:47800", "MacBook:47801"] {
            let index = ServerColor.index(for: host)
            #expect((0..<ServerColor.count).contains(index))
            #expect(index == ServerColor.index(for: host))
        }
    }
}
