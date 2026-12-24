import CoreGraphics

/// Whether a Mac server's child window (a dialog, a settings window) gets a stage of its own on the iPad and Android instead of
/// floating over its window: one with a close button of its own (`WindowInfo.closeButtonOrigin`, a window with a title bar)
/// does; menus, lists, input-method candidates and alerts, which have none, float over the stage that is shown (I-60 /
/// A-65). Decided once, when its stream starts. `dm-client-core` `child_stage` is the same rule; both pass
/// `Tests/Fixtures/client/child-stage.json`.
// parity: P-child-stage
public enum ChildStage {
    public static func isStaged(isChild: Bool, isDisplay: Bool, closeButtonOrigin: CGPoint?) -> Bool {
        isChild && !isDisplay && closeButtonOrigin != nil
    }
}
