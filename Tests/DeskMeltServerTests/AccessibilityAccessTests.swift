import DMLocalization
import Foundation
import Testing

struct AccessibilityAccessTests {
    @Test func aGrantForSomeAppsIsNotEnough() {
        #expect(AccessibilityAccess.scope(isTrusted: true, isTrustedForAllApps: false) == .someApps)
        #expect(AccessibilityAccess.scope(isTrusted: true, isTrustedForAllApps: true) == .allApps)
        #expect(AccessibilityAccess.scope(isTrusted: false, isTrustedForAllApps: false) == .none)
    }

    /// Before macOS 27.3 there is one grant, for every app.
    @Test func olderSystemsHaveOneGrant() {
        #expect(AccessibilityAccess.scope(isTrusted: true, isTrustedForAllApps: nil) == .allApps)
        #expect(AccessibilityAccess.scope(isTrusted: false, isTrustedForAllApps: nil) == .none)
    }

    @Test func guidanceOnlyWhereTheSystemDoesNotPrompt() {
        #expect(AccessibilityAccess.guidance(for: .allApps) == nil)
        if #available(macOS 27.3, *) {
            #expect(AccessibilityAccess.guidance(for: .none) != nil)
            #expect(AccessibilityAccess.guidance(for: .someApps) != AccessibilityAccess.guidance(for: .none))
            #expect(AccessibilityAccess.name == L10n.text("System & App Protection Override"))
        } else {
            #expect(AccessibilityAccess.guidance(for: .none) == nil)
            #expect(AccessibilityAccess.name == L10n.text("Accessibility"))
        }
    }
}
