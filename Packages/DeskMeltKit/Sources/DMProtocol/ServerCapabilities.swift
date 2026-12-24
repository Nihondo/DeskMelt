// parity: P-capabilities
extension ServerCapability {
    /// What a server lists in its `helloAck`: an explicit list, in declaration order, so that a new case is never offered
    /// by default (the Mac server used to list every case it did not exclude). The Windows server uses
    /// `dm_core::capabilities::offered`; both pass `Tests/Fixtures/server/capabilities.json`.
    /// - Parameters:
    ///   - platform: the server's system. Screen unlock exists only on the Mac (the Windows secure desktop refuses
    ///     injected keys); a virtual game controller only on Windows (CoreHID's needs an entitlement only Apple grants);
    ///     desktop widgets only on the Mac.
    ///   - allowsFileTransfer: the server's setting; file drop and drag-out exist only with it.
    ///   - hasVirtualGamepad: ViGEmBus answered (Windows); ignored on the Mac.
    public static func offered(by platform: ServerPlatform, allowsFileTransfer: Bool, hasVirtualGamepad: Bool) -> [ServerCapability] {
        var list: [ServerCapability] = [.remoteMenus, .appLaunch]
        if platform == .macOS { list.append(.screenUnlock) }
        list += [.textCaret, .audio, .clipboard, .cursor, .displays]
        if allowsFileTransfer { list += [.fileDrop, .fileDragOut] }
        // Notifications are always listed: the setting is read when one is sent, so a client that asked while it was off
        // gets them once it is turned on.
        list += [.screenshot, .notifications]
        if platform == .windows && hasVirtualGamepad { list.append(.virtualGamepad) }
        list += [.uiElements, .serverLogs, .streamActivity]
        // Desktop widgets exist only on the Mac (Windows 11 keeps its widgets inside the Widgets board).
        if platform == .macOS { list.append(.widgets) }
        return list
    }
}
