import Testing

/// G-79: the apps of the windows shown are looked up in the on-screen list; the full list only when one is missing.
struct AudioCaptureSessionTests {
    @Test func theOnScreenListIsEnoughWhenEveryAppIsInIt() {
        #expect(!AudioCaptureSession.needsFullContent([10, 20], found: [5, 10, 20, 30]))
    }

    @Test func anAppMissingFromTheOnScreenListNeedsTheFullList() {
        #expect(AudioCaptureSession.needsFullContent([10, 40], found: [5, 10, 20, 30]))
    }

    @Test func noAppsNeedNoFullList() {
        #expect(!AudioCaptureSession.needsFullContent([], found: []))
    }
}
