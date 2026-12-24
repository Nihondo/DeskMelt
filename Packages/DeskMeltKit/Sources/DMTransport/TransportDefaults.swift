/// Defaults shared by the server listener and the client connector.
public enum TransportDefaults {
    /// TCP port the server listens on unless overridden with `--port`.
    public static let serverPort: UInt16 = 47800
}
