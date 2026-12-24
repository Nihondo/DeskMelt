import DMProtocol
import Foundation
import Network
import Synchronization
import Testing
@testable import DMTransport

@Suite struct RemoteAddressPolicyTests {
    @Test(arguments: [
        ([127, 0, 0, 1], true),
        ([100, 64, 0, 1], true),
        ([100, 101, 102, 103], true),
        ([100, 127, 255, 255], true),
        ([100, 128, 0, 1], false),
        ([100, 63, 255, 255], false),
        ([192, 168, 1, 10], false),
        ([10, 0, 0, 1], false),
    ] as [([UInt8], Bool)])
    func ipv4(_ bytes: [UInt8], _ allowed: Bool) {
        #expect(RemoteAddressPolicy.isAllowed(ipv4: bytes) == allowed)
    }

    @Test(arguments: [
        ("::1", true),
        ("fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", true),
        ("::ffff:100.100.1.1", true),
        ("::ffff:192.168.1.1", false),
        ("fe80::1", false),
        ("2001:db8::1", false),
    ])
    func ipv6(_ text: String, _ allowed: Bool) throws {
        let address = try #require(IPv6Address(text))
        #expect(RemoteAddressPolicy.isAllowed(ipv6: [UInt8](address.rawValue)) == allowed)
    }

    @Test func addressesForWhois() {
        #expect(RemoteAddressPolicy.address(of: .hostPort(host: "100.101.102.103", port: 1)) == "100.101.102.103")
        #expect(RemoteAddressPolicy.address(of: .hostPort(host: "::ffff:100.1.2.3", port: 1)) == "100.1.2.3")
        #expect(RemoteAddressPolicy.address(of: .hostPort(host: "fd7a:115c:a1e0::b033:df76", port: 1)) == "fd7a:115c:a1e0::b033:df76")
        #expect(RemoteAddressPolicy.isLoopback(.hostPort(host: "127.0.0.1", port: 1)))
        #expect(RemoteAddressPolicy.isLoopback(.hostPort(host: "::1", port: 1)))
        #expect(!RemoteAddressPolicy.isLoopback(.hostPort(host: "100.101.102.103", port: 1)))
    }

    @Test func endpoint() {
        #expect(RemoteAddressPolicy.isAllowed(.hostPort(host: "127.0.0.1", port: 1)))
        #expect(!RemoteAddressPolicy.isAllowed(.hostPort(host: "192.168.0.2", port: 1)))
        #expect(!RemoteAddressPolicy.isAllowed(.hostPort(host: "example.com", port: 1)))
    }
}

@Suite struct PairingCodeTests {
    @Test func generatesGroupedCodesFromAlphabet() {
        let code = PairingCode.generate()
        #expect(code.count == 19)
        #expect(code.split(separator: "-").map(\.count) == [4, 4, 4, 4])
        #expect(code.allSatisfy { $0 == "-" || "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains($0) })
        #expect(PairingCode.generate() != code)
    }

    @Test func matchesIgnoringCaseSpacesAndDashes() {
        #expect(PairingCode.matches("7kq2 m9xd-4r1f zb0c", "7KQ2-M9XD-4R1F-ZB0C"))
        #expect(!PairingCode.matches("7KQ2-M9XD-4R1F-ZB0D", "7KQ2-M9XD-4R1F-ZB0C"))
        #expect(!PairingCode.matches("7KQ2-M9XD", "7KQ2-M9XD-4R1F-ZB0C"))
        #expect(!PairingCode.matches("", ""))
    }
}

@Suite struct ClockOffsetEstimatorTests {
    @Test func usesSampleWithShortestRoundTrip() {
        var estimator = ClockOffsetEstimator()
        #expect(estimator.offset == nil)
        // Server clock is 1_000_000 ahead. A slow sample with asymmetric delay skews its midpoint.
        estimator.add(clientSent: 0, serverTime: 1_000_000 + 9_000, clientReceived: 10_000)
        estimator.add(clientSent: 20_000, serverTime: 1_000_000 + 20_500, clientReceived: 21_000)
        #expect(estimator.offset == 1_000_000)
        #expect(estimator.lastRoundTrip == 1_000)
        #expect(estimator.clientTime(fromServerTime: 1_500_000) == 500_000)
    }

    @Test func dropsOldestBeyondCapacity() {
        var estimator = ClockOffsetEstimator(capacity: 2)
        estimator.add(clientSent: 0, serverTime: 100, clientReceived: 0)
        estimator.add(clientSent: 0, serverTime: 500, clientReceived: 10)
        estimator.add(clientSent: 0, serverTime: 700, clientReceived: 10)
        #expect(estimator.offset == 495)
    }

    @Test func ignoresInvertedTimestamps() {
        var estimator = ClockOffsetEstimator()
        estimator.add(clientSent: 10, serverTime: 0, clientReceived: 5)
        #expect(estimator.offset == nil)
    }
}

@Suite struct MessageConnectionTests {
    /// Echo server on loopback: every message received is sent back.
    @Test func exchangesMessagesOverLoopback() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let serverConnections = Mutex<[MessageConnection]>([])
        listener.newConnectionHandler = { connection in
            let server = MessageConnection(connection: connection, label: "test.server")
            serverConnections.withLock { $0.append(server) }
            server.start { event in
                if case .message(let message) = event { server.send(message) }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port?.rawValue ?? 0)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.listener"))
        }
        defer { listener.cancel() }

        let sent: [WireMessage] = [
            .control(.ping(clientTime: 42)),
            .video(VideoPacket(streamID: 1, frameSequence: 1, captureTime: 2, codec: .hevc, isKeyFrame: true,
                               nalUnitHeaderLength: 4, parameterSets: [Data([1, 2, 3])],
                               data: Data(repeating: 0xAB, count: 2_000_000))),
            .control(.listWindows),
        ]
        let client = MessageConnection(host: "127.0.0.1", port: port)
        let received = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<[WireMessage], Error>) in
            let collected = Mutex<[WireMessage]>([])
            client.start { event in
                switch event {
                case .ready:
                    sent.forEach { client.send($0) }
                case .message(let message):
                    let all = collected.withLock { $0.append(message); return $0 }
                    if all.count == sent.count {
                        client.cancel()
                        continuation.resume(returning: all)
                    }
                case .closed(let reason):
                    if collected.withLock({ $0.count }) < sent.count {
                        continuation.resume(throwing: TestFailure(reason ?? "closed"))
                    }
                }
            }
        }
        #expect(received == sent)
    }
}

private struct TestFailure: Error {
    let message: String
    init(_ message: String) { self.message = message }
}

@Suite struct TailscaleStatusTests {
    @Test func listsMacAndWindowsPeersOnlineFirst() throws {
        let json = """
        {
          "BackendState": "Running",
          "Self": {"DNSName": "self.tail.ts.net.", "OS": "macOS", "Online": true, "TailscaleIPs": ["100.1.1.1"]},
          "Peer": {
            "a": {"DNSName": "zeta.tail.ts.net.", "HostName": "Zeta", "OS": "macOS", "Online": false, "TailscaleIPs": ["100.2.2.2"]},
            "b": {"DNSName": "gadget.tail.ts.net.", "HostName": "iMac", "OS": "macOS", "Online": true,
                  "TailscaleIPs": ["100.101.102.103", "fd7a:115c:a1e0::1"]},
            "c": {"DNSName": "kvm.tail.ts.net.", "OS": "linux", "Online": true, "TailscaleIPs": ["100.3.3.3"]},
            "d": {"DNSName": "", "OS": "macOS", "Online": true},
            "e": {"DNSName": "alpha.tail.ts.net.", "OS": "macOS", "Online": true},
            "f": {"DNSName": "desktop-pc.tail.ts.net.", "OS": "windows", "Online": true, "TailscaleIPs": ["100.4.4.4"]},
            "g": {"DNSName": "pixel.tail.ts.net.", "OS": "android", "Online": true}
          }
        }
        """
        let peers = try TailscaleStatus.serverPeers(fromJSON: Data(json.utf8))
        #expect(peers.map(\.name) == ["alpha", "desktop-pc", "gadget", "zeta"])
        #expect(peers[2] == TailscalePeer(dnsName: "gadget.tail.ts.net", name: "gadget",
                                          addresses: ["100.101.102.103", "fd7a:115c:a1e0::1"], isOnline: true))
        #expect(peers[0].addresses.isEmpty)
        #expect(!peers[3].isOnline)
    }

    @Test func readsUserIDs() throws {
        let status = #"{"Self": {"DNSName": "m4.ts.net.", "OS": "macOS", "Online": true, "UserID": 1000000000000001}, "Peer": {}}"#
        #expect(try TailscaleStatus.selfUserID(fromJSON: Data(status.utf8)) == 1000000000000001)
        let whois = #"{"Node": {"Name": "imac.ts.net.", "User": 1000000000000001}, "UserProfile": {"ID": 1000000000000001, "LoginName": "a@example.com"}, "CapMap": null}"#
        let user = try TailscaleStatus.whoisUser(fromJSON: Data(whois.utf8))
        #expect(user.id == 1000000000000001)
        #expect(user.loginName == "a@example.com")
        #expect(try TailscaleStatus.selfUserID(fromJSON: Data(#"{"Peer": null}"#.utf8)) == nil)
    }

    @Test func readsOwnAddress() throws {
        let named = #"{"Self": {"DNSName": "m4.ts.net.", "UserID": 1, "TailscaleIPs": ["100.64.0.2", "fd7a::2"]}}"#
        #expect(try TailscaleStatus.selfAddress(fromJSON: Data(named.utf8)) == "m4.ts.net")
        let unnamed = #"{"Self": {"DNSName": "", "UserID": 1, "TailscaleIPs": ["fd7a::2", "100.64.0.2"]}}"#
        #expect(try TailscaleStatus.selfAddress(fromJSON: Data(unnamed.utf8)) == "100.64.0.2")
        #expect(try TailscaleStatus.selfAddress(fromJSON: Data(#"{"Peer": null}"#.utf8)) == nil)
    }

    @Test func handlesNoPeers() throws {
        #expect(try TailscaleStatus.serverPeers(fromJSON: Data(#"{"BackendState": "Stopped", "Peer": null}"#.utf8)).isEmpty)
        #expect(throws: (any Error).self) { try TailscaleStatus.serverPeers(fromJSON: Data("not json".utf8)) }
    }

    @Test func parsesRealOutputIfAvailable() throws {
        let cli = "/Applications/Tailscale.app/Contents/MacOS/Tailscale"
        guard FileManager.default.isExecutableFile(atPath: cli) else { return }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: cli)
        process.arguments = ["status", "--json"]
        // Without a terminal the app binary starts its GUI instead (as it does when DeskMelt runs it).
        process.environment = ["TAILSCALE_BE_CLI": "1"]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { return }
        _ = try TailscaleStatus.serverPeers(fromJSON: data)
    }
}

@Suite struct PairingLinkTests {
    @Test func roundTripsEveryField() throws {
        let link = PairingLink(host: "imac.tailnet.ts.net", port: 7000, code: "7KQ2-M9XD-4R1F-ZB0C", name: "iMac & 書斎")
        let text = try #require(link.url?.absoluteString)
        #expect(text.hasPrefix("deskmelt://pair?host=imac.tailnet.ts.net&port=7000&code=7KQ2-M9XD-4R1F-ZB0C&name="))
        #expect(PairingLink(text) == link)
    }

    @Test func nameIsOptional() {
        #expect(PairingLink("deskmelt://pair?host=100.64.0.1&port=7000&code=AAAA") == PairingLink(host: "100.64.0.1", port: 7000, code: "AAAA"))
    }

    @Test func toleratesSurroundingWhitespaceAndCase() {
        #expect(PairingLink("  DeskMelt://pair?host=h&port=1&code=c\n")?.host == "h")
    }

    @Test(arguments: [
        "https://pair?host=h&port=1&code=c",
        "deskmelt://other?host=h&port=1&code=c",
        "deskmelt://pair?port=1&code=c",
        "deskmelt://pair?host=h&port=1",
        "deskmelt://pair?host=h&port=0&code=c",
        "deskmelt://pair?host=h&port=70000&code=c",
        "deskmelt://pair?host=h&port=x&code=c",
        "deskmelt://pair?host=&port=1&code=c",
        "just some text",
    ])
    func rejectsAnythingElse(_ text: String) {
        #expect(PairingLink(text) == nil)
    }
}
