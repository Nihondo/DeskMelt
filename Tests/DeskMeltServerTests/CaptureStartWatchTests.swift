import Testing

/// G-81: a stream whose capture delivers nothing is given up after five seconds in which the screen could be captured.
struct CaptureStartWatchTests {
    @Test func aSampleEndsTheWatch() {
        var watch = CaptureStartWatch()
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 100) == .waiting)
        #expect(watch.check(hasDeliveredSample: true, canCapture: true, now: 101) == .delivered)
    }

    @Test func fiveSilentSecondsFail() {
        var watch = CaptureStartWatch()
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 100) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 104.9) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 105) == .failed)
    }

    @Test func timeWhileTheScreenCannotBeCapturedDoesNotCount() {
        var watch = CaptureStartWatch()
        #expect(watch.check(hasDeliveredSample: false, canCapture: false, now: 100) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: false, now: 200) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 201) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 205.5) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 206) == .failed)
    }

    @Test func aLockInTheMiddleStartsTheTimeAgain() {
        var watch = CaptureStartWatch()
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 100) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 104) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: false, now: 105) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 106) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 110) == .waiting)
        #expect(watch.check(hasDeliveredSample: false, canCapture: true, now: 111) == .failed)
    }
}
