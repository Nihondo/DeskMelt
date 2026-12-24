import CoreGraphics
import DMProtocol
import XCTest

/// The windows are rows of `docs/tests/m21-system-dialogs-20261203/keychain.txt`, `firstlaunch.txt` and `auth.txt`.
final class SystemDialogDetectorTests: XCTestCase {
    private let processes: [pid_t: SystemDialogDetector.Process] = [
        38215: .init(bundleID: "com.apple.SecurityAgent", name: "SecurityAgent"),
        604: .init(bundleID: "com.apple.coreservices.uiagent", name: "CoreServicesUIAgent"),
        415: .init(bundleID: "com.apple.WindowServer", name: "Window Server"),
        631: .init(bundleID: "com.apple.dock", name: "Dock"),
        610: .init(bundleID: "com.apple.WindowManager", name: "WindowManager"),
        38192: .init(bundleID: "com.apple.keychainaccess", name: "キーチェーンアクセス"),
        700: .init(bundleID: "com.apple.systempreferences", name: "システム設定"),
    ]
    private let oneDisplay = [CGRect(x: 0, y: 0, width: 1280, height: 800)]

    private func window(_ pid: pid_t, layer: Int, _ x: Double, _ y: Double, _ width: Double, _ height: Double,
                        alpha: Double = 1) -> [String: Any] {
        [kCGWindowOwnerPID as String: Int(pid), kCGWindowLayer as String: layer, kCGWindowAlpha as String: alpha,
         kCGWindowBounds as String: CGRect(x: x, y: y, width: width, height: height).dictionaryRepresentation]
    }

    private func find(_ windows: [[String: Any]], displays: [CGRect]? = nil) -> RemoteSystemDialog? {
        SystemDialogDetector.find(windows: windows, process: { self.processes[$0] }, displays: displays ?? oneDisplay)
    }

    private var desktop: [[String: Any]] {
        [window(415, layer: 24, 0, 0, 1280, 30), window(631, layer: 20, 0, 0, 1280, 800),
         window(38192, layer: 0, 55, 134, 877, 533), window(610, layer: -2_147_483_624, 0, 0, 1280, 800)]
    }

    func testTheKeychainPromptOfSecurityAgentIsFound() {
        let dialog = find([window(38215, layer: 1000, 423, 162, 434, 200)] + desktop)
        XCTAssertEqual(dialog, RemoteSystemDialog(bundleID: "com.apple.SecurityAgent", appName: "SecurityAgent",
                                                  displayWindowID: WindowInfo.displayWindowID(index: 0)))
    }

    func testTheFirstOpeningPromptOfCoreServicesUIAgentIsFound() {
        let dialog = find([window(604, layer: 8, 435, 64, 410, 424)] + desktop)
        XCTAssertEqual(dialog?.bundleID, "com.apple.coreservices.uiagent")
        XCTAssertEqual(dialog?.appName, "CoreServicesUIAgent")
    }

    func testOrdinaryWindowsTheMenuBarTheDockAndSystemSettingsAuthenticationAreNot() {
        XCTAssertNil(find(desktop))
        XCTAssertNil(find([window(700, layer: 0, 390, 250, 500, 300)] + desktop))
    }

    func testHiddenOrTinyWindowsOfTheAgentsAreNot() {
        XCTAssertNil(find([window(38215, layer: 1000, 423, 162, 434, 200, alpha: 0)] + desktop))
        XCTAssertNil(find([window(38215, layer: 1000, 0, 0, 40, 20)] + desktop))
    }

    func testAnUnknownProcessIsNot() {
        XCTAssertNil(find([window(9999, layer: 1000, 423, 162, 434, 200)]))
    }

    func testTheDisplayIsTheOneUnderTheDialogsCenter() {
        let displays = [CGRect(x: 0, y: 0, width: 1280, height: 800), CGRect(x: 1280, y: 0, width: 1920, height: 1080)]
        let dialog = find([window(38215, layer: 1000, 1700, 400, 434, 200)], displays: displays)
        XCTAssertEqual(dialog?.displayWindowID, WindowInfo.displayWindowID(index: 1))
        let offScreen = find([window(38215, layer: 1000, -900, 400, 434, 200)], displays: displays)
        XCTAssertEqual(offScreen?.displayWindowID, WindowInfo.displayWindowID(index: 0))
    }
}
