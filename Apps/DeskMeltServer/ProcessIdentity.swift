import Darwin

/// Whether a process is still the one that was there before (G-82). `NSRunningApplication(processIdentifier:)` once
/// returned nil for a VS Code that had been running for days (a Mac client test machine, 2026-12-07): `WindowTracker` took that for a quit
/// app and ended the stream of its window twice. The kernel's process table is asked instead, and the start time tells a
/// process from a later one that got the same number.
struct ProcessIdentity: Equatable, Sendable {
    let processID: pid_t
    /// When the process started (microseconds since 1970).
    let startTime: UInt64

    /// The process `processID` as it is now; nil when there is none.
    init?(processID: pid_t) {
        guard let startTime = Self.startTime(of: processID) else { return nil }
        self.processID = processID
        self.startTime = startTime
    }

    /// Whether the process still runs: the same number with the same start time.
    var isRunning: Bool { Self.startTime(of: processID) == startTime }

    private static func startTime(of processID: pid_t) -> UInt64? {
        guard processID > 0 else { return nil }
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var name: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, processID]
        // A zombie (ended, its parent has not collected it yet) keeps its entry and start time but runs no more.
        guard sysctl(&name, UInt32(name.count), &info, &size, nil, 0) == 0, size > 0, info.kp_proc.p_pid == processID,
              info.kp_proc.p_stat != SZOMB else {
            return nil
        }
        let start = info.kp_proc.p_un.__p_starttime
        guard start.tv_sec >= 0, start.tv_usec >= 0 else { return nil }
        return UInt64(start.tv_sec) * 1_000_000 + UInt64(start.tv_usec)
    }
}
