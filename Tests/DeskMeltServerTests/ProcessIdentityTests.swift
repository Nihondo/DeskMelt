import Foundation
import Testing

/// G-82: a window's app counts as quit only when its process is gone from the kernel's process table.
struct ProcessIdentityTests {
    @Test func ownProcessRuns() throws {
        let identity = try #require(ProcessIdentity(processID: getpid()))
        #expect(identity.isRunning)
        #expect(ProcessIdentity(processID: getpid()) == identity)
    }

    @Test func endedProcessDoesNotRun() throws {
        let child = Process()
        child.executableURL = URL(fileURLWithPath: "/bin/sleep")
        child.arguments = ["30"]
        try child.run()
        let identity = try #require(ProcessIdentity(processID: child.processIdentifier))
        #expect(identity.isRunning)
        child.terminate()
        child.waitUntilExit()
        #expect(!identity.isRunning)
        #expect(ProcessIdentity(processID: child.processIdentifier) == nil)
    }

    /// Review 2026-12-08: an ended process that its parent has not collected yet (a zombie) keeps its entry in the table.
    @Test func zombieDoesNotRun() throws {
        var pid: pid_t = 0
        let arguments: [UnsafeMutablePointer<CChar>?] = [strdup("/bin/sleep"), strdup("30"), nil]
        defer { arguments.forEach { free($0) } }
        try #require(posix_spawn(&pid, "/bin/sleep", nil, nil, arguments, environ) == 0)
        let identity = try #require(ProcessIdentity(processID: pid))
        #expect(identity.isRunning)
        kill(pid, SIGKILL)
        // Not collected: it stays a zombie until `waitpid` below.
        let deadline = Date().addingTimeInterval(5)
        while identity.isRunning, Date() < deadline { usleep(10_000) }
        #expect(!identity.isRunning)
        #expect(ProcessIdentity(processID: pid) == nil)
        var status: Int32 = 0
        #expect(waitpid(pid, &status, 0) == pid)
    }

    @Test func noProcessHasNoIdentity() {
        #expect(ProcessIdentity(processID: 0) == nil)
        #expect(ProcessIdentity(processID: -1) == nil)
    }
}
