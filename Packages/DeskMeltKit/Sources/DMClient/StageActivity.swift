import DMProtocol

// parity: P-stage-activity
/// How much of a window's stream the iPad / iPhone and Android use (`setStreamActivity`): the window on the visible stage
/// and the dialogs over it are shown, every other open window is in the background, and nothing is watched while the app
/// is in the background. Picture in Picture shows the window alone, so only its own stream goes on. The Rust side is
/// `dm_client_core::stage_activity`; both pass `Tests/Fixtures/stage/stage-activity.json`.
public enum StageActivity {
    /// Where the user looks at the stage.
    public enum Viewing: String, CaseIterable, Sendable {
        /// In the app.
        case stage
        /// In the system's Picture in Picture window, over another app.
        case pictureInPicture
        /// Nowhere: the app is in the background, or Picture in Picture is paused.
        case nothing
    }

    /// What iOS's Picture in Picture window does. Android's has no pause button, and its app says by itself when it stops.
    public enum PictureInPicture: CaseIterable, Sendable {
        /// Not there, or it shows nothing any more.
        case off
        case playing
        /// The user's pause button: the picture is there but not wanted, also while the app is in front.
        case paused
    }

    public static func viewing(isAppInBackground: Bool, pictureInPicture: PictureInPicture) -> Viewing {
        if pictureInPicture == .paused { return .nothing }
        guard isAppInBackground else { return .stage }
        return pictureInPicture == .playing ? .pictureInPicture : .nothing
    }

    /// What a window is to the stage.
    public enum Place: String, CaseIterable, Sendable {
        /// The window on the stage.
        case shown
        /// A dialog drawn over the window on the stage.
        case dialog
        case other
    }

    /// `isStageVisible` is false while the server list is shown; `isControlsOnly` is true for a window this device works
    /// without a picture ("Controls Only").
    public static func level(viewing: Viewing, place: Place, isStageVisible: Bool, isControlsOnly: Bool) -> StreamActivity {
        guard !isControlsOnly else { return .suspended }
        switch viewing {
        case .stage: return isStageVisible && place != .other ? .active : .background
        case .pictureInPicture: return isStageVisible && place == .shown ? .active : .suspended
        case .nothing: return .suspended
        }
    }
}
