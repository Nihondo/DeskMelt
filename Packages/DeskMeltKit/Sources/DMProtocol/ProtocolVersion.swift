// parity: P-protocol
/// Version of the wire protocol exchanged in `hello` / `helloAck`.
public enum ProtocolVersion {
    /// 2: frame acknowledgements (`frameAck`) drive the server's flow control.
    /// 3: audio (`setAudio`, `AudioPacket`).
    /// 4: screen lock (`sessionState`, `unlockScreen`).
    /// 5: app icons for the client's Dock proxies (`requestAppIcon`, `appIcon`).
    /// 6: window drags started by remote apps move the client's window (`beginWindowDrag`).
    /// 7: text composed with the client's input method (`InputEvent.text`).
    /// 8: closing remote windows from the client (`closeWindow`).
    /// 9: whole displays listed as windows (`WindowInfo.displayID`).
    /// 10: the text caret while the client's software keyboard is up (`setCaretTracking`, `textCaret`).
    /// 11: low quality (`StreamPriority.lowQuality`).
    /// 12: audio packets carry the time the server sent them (`AudioPacket.sendTime`).
    /// 13: audio packets of other lengths than 20 ms (`AudioFormat.framesPerPacket`; 10 ms from a process tap).
    /// 14: Dock apps and launch (`listApps`, `appList`, `launchApp`, `appLaunched`), list actions (`closeRemoteWindow`, `quitApp`).
    /// 15: the server's platform, capabilities and instance (`HelloAck.serverPlatform`, `capabilities`, `serverInstanceID`).
    /// 16: file transfer by drag and drop (frame kind `file`, `offerFiles` and the messages around it, `fileDrop` / `fileDragOut`).
    /// 17: lossless window pictures taken on the server (`requestScreenshot`, `screenshotFailed`, `FilePurpose.screenshot`, `screenshot`).
    /// 18: notifications shown on the server (`setNotificationForwarding`, `remoteNotification`, `openNotification`, `notificationOpened`, `notifications`).
    /// 19: game controllers reproduced by a virtual controller on the server (frame kind `gamepad`, `GamepadPacket`, `virtualGamepad`).
    /// 20: UI element tree queries and actions (`uiElements`, `OpenStream.includesOwnApps`, `requestElements`, `performElementAction`).
    /// 21: non-activating menu bar read (`requestMenuBar`).
    /// 22: a window's whole element tree through a display stream (`ElementQuery.scope`), and Secure Event Input in
    /// the session state (`RemoteSessionState.isSecureInputActive`). Both are optional fields an older peer would
    /// skip without noticing (an old server answers `scope` with a single element), hence the new version.
    /// 23: recent lines of the server's own log (`requestLogs`, `logs`, `logsFailed`, `serverLogs`).
    /// 24: how much a client uses a stream (`setStreamActivity`, `StreamActivity`, `streamActivity`).
    /// 25: the JIS keys a Mac keyboard has no key code for (変換, 無変換, 半角/全角, カタカナひらがな) travel as `JISKeyCode`
    /// 0x100…0x103 in `InputEvent.key`. A server that does not know them would post a virtual key that does not exist,
    /// so a mixed pair is refused. Each server turns them into what its input method takes.
    /// 26: the keyboard type a client found out after `hello` (`setKeyboardType`): a Mac server types the following keys with
    /// that layout (40 ANSI, 41 ISO, 42 JIS). An older server would drop the connection at the unknown case.
    /// 27: `HelloAck.pairingCode` (G-94): a client let in with the six-digit code the server shows gets the server's pairing
    /// code and keeps that one. An older client would keep the six digits, which work only once.
    /// 28: `windowOpenedByInput` (G-100): the server tells the client that its own operation brought up a window of its
    /// own, which the client opens. An older client would drop the connection at the unknown case.
    /// 29: `listWidgets` / `requestWidgetPictures` and capability `widgets` (G-102): a Mac server's desktop widgets, to
    /// look at. An older peer would drop the connection at the unknown case.
    public static let current: UInt16 = 29
}
