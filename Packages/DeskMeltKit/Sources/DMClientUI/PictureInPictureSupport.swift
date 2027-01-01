#if os(iOS)
import AVKit

/// Whether this iPad or iPhone can show a picture over other apps (I-76): without it neither the menu nor the settings offer it.
public enum PictureInPictureSupport {
    public static let isSupported = AVPictureInPictureController.isPictureInPictureSupported()
}
#endif
