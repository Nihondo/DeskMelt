// parity: P-encoding-policy
/// What a server accepts from a client's `openStream` and `requestThumbnail` (the Windows server uses
/// `dm_core::encoding_policy`). Both pass the cases of `Tests/Fixtures/server/encoding-policy.json`.
public enum EncodingPolicy {
    /// The highest frame rate a stream ever runs at.
    public static let maxFrameRate = 120
    /// The range of a thumbnail's largest side, in pixels.
    public static let thumbnailPixelSize = 16...2048

    /// The frame rate a stream runs at: what the client asked for, never above the server's setting, within 1...120.
    public static func frameRate(requested: Int?, serverMaximum: Int) -> Int {
        min(max(min(requested ?? serverMaximum, serverMaximum), 1), maxFrameRate)
    }

    /// The largest side of a thumbnail a client asked for, within 16...2048 pixels.
    public static func thumbnailPixelSize(_ requested: Int) -> Int {
        min(max(requested, thumbnailPixelSize.lowerBound), thumbnailPixelSize.upperBound)
    }

    /// The profile a stream uses: the client's (or the server's) with the frame rate the server allows.
    public static func profile(requested: EncodingProfile?, server: EncodingProfile) -> EncodingProfile {
        var profile = requested ?? server
        profile.maxFrameRate = frameRate(requested: requested?.maxFrameRate, serverMaximum: server.maxFrameRate)
        return profile
    }
}
