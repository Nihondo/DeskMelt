import DMInput
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/control-target.json` are run by `dm-core/src/control_target.rs` too
/// (P-control-target).
@Suite struct ControlTargetTests {
    private struct Fixture: Decodable {
        var goneTime: Double
        var ownInputTime: Double
        var tolerance: Double
        var targets: [Case<Step>]
        var pointers: [Case<PointerStep>]
    }

    private struct Case<Item: Decodable>: Decodable {
        var name: String
        var steps: [Item]
    }

    private enum Value: Decodable, Equatable {
        case number(Int)
        case text(String)

        init(from decoder: Decoder) throws {
            let container = try decoder.singleValueContainer()
            self = if let number = try? container.decode(Int.self) { .number(number) } else { .text(try container.decode(String.self)) }
        }

        var number: Int { if case .number(let number) = self { number } else { -1 } }
        var text: String { if case .text(let text) = self { text } else { "" } }
    }

    /// One thing a client did, then what holds after it.
    private struct Step: Decodable {
        var action: String
        var session: Int
        var stream: UInt32?
        var window: UInt32?
        var isOn: Bool?
        var target: [Int]?
        var roles: [[Value]]?
        var operated: [[Int]]?
    }

    private struct Message: Decodable {
        var streamID: UInt32
        var position: NormalizedPoint?
    }

    private struct Place: Decodable {
        var streamID: UInt32
        var frame: CGRect
        var isDialog: Bool
    }

    private struct PointerStep: Decodable {
        var ownMove: Message?
        var role: PointerRole?
        var location: [Double]?
        var places: [Place]?
        var preferred: UInt32?
        var sinceOwnInput: Double?
        var messages: [Message]?
    }

    private static func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/control-target.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    @Test func theTargetsSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(fixture.targets.count >= 7)
        for item in fixture.targets {
            var book = ControlTarget<Int>()
            for (index, step) in item.steps.enumerated() {
                let label = "\(item.name) #\(index)"
                let stream = step.stream ?? 0, window = step.window ?? 0, isOn = step.isOn ?? false
                switch step.action {
                case "choose": book.choose(session: step.session, streamID: stream, windowID: window, isActive: isOn)
                case "active": book.setActive(session: step.session, streamID: stream, isActive: isOn)
                case "follow": book.follow(session: step.session, streamID: stream, windowID: window)
                case "endStream": book.endStream(session: step.session, streamID: stream)
                case "controlsOnly": book.setControlsOnly(session: step.session, isEnabled: isOn)
                case "endSession": book.endSession(step.session)
                case "pointer": book.notePointer(session: step.session)
                default: Issue.record("\(label): \(step.action)")
                }
                let target = book.target.map { [$0.session, Int($0.streamID), Int($0.windowID)] }
                #expect(target == step.target, "\(label)")
                for role in step.roles ?? [] {
                    #expect(book.pointerRole(of: role[0].number).rawValue == role[1].text, "\(label): role of \(role[0].number)")
                }
                for expected in step.operated ?? [] {
                    let found = book.operatedView(session: expected[0], windowID: UInt32(expected[1]))
                    #expect(found?.session ?? 0 == expected[2], "\(label): operated \(expected)")
                    #expect(Int(found?.streamID ?? 0) == expected[3], "\(label): operated \(expected)")
                }
            }
        }
    }

    @Test func thePointerReportsSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(fixture.goneTime == ControlTarget<Int>.goneTime)
        #expect(fixture.ownInputTime == PointerReport.ownInputTime)
        #expect(fixture.tolerance == PointerReport.tolerance)
        #expect(fixture.pointers.count >= 6)
        for item in fixture.pointers {
            var report = PointerReport()
            for (index, step) in item.steps.enumerated() {
                if let own = step.ownMove {
                    report.noteOwnMove(streamID: own.streamID, position: try #require(own.position))
                    continue
                }
                let location = try #require(step.location)
                let places = (step.places ?? []).map { PointerReport.Place(streamID: $0.streamID, frame: $0.frame, isDialog: $0.isDialog) }
                let messages = report.messages(role: try #require(step.role), location: CGPoint(x: location[0], y: location[1]),
                                               places: places, preferred: step.preferred, sinceOwnInput: step.sinceOwnInput)
                let expected = (step.messages ?? []).map { PointerReport.Message(streamID: $0.streamID, position: $0.position) }
                #expect(messages == expected, "\(item.name) #\(index)")
            }
        }
    }

    @Test func anEndedStreamHasNothingTakenAway() {
        var report = PointerReport()
        let places = [PointerReport.Place(streamID: 1, frame: CGRect(x: 0, y: 0, width: 100, height: 100), isDialog: false)]
        let at = CGPoint(x: 50, y: 50)
        #expect(report.messages(role: .display, location: at, places: places, preferred: 1, sinceOwnInput: nil).count == 1)
        report.endStream(1)
        #expect(report.messages(role: .none, location: at, places: [], preferred: nil, sinceOwnInput: nil).isEmpty)
        #expect(report.messages(role: .display, location: at, places: places, preferred: 1, sinceOwnInput: nil).count == 1)
        report.reset()
        #expect(report.messages(role: .display, location: at, places: places, preferred: 1, sinceOwnInput: nil).count == 1)
    }
}
