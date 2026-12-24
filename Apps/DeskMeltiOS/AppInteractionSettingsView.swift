import DMClientUI
import SwiftUI

/// "App Controls…" of the app input goes to: the same form as Settings › App Settings (G-95); the stage's live hooks
/// (`WindowStage.appControlsLive`) make its choices act at once.
struct AppInteractionSettingsView: View {
    let model: StageMenuModel
    let appKey: String
    let appName: String

    var body: some View {
        AppControlsForm(settings: model.settings, appKey: appKey, appName: appName)
    }
}

extension WindowStage {
    /// What `AppControlsForm` does beyond remembering, for the app input goes to while the stage is on screen.
    func appControlsLive(_ appKey: String) -> AppControlsLive? {
        guard isPresented, keyPalette.appKey == appKey else { return nil }
        let palette = keyPalette
        return AppControlsLive(canSendAsController: { palette.canSendControllerDirectly },
                               setFloating: { [weak self] in self?.setKeyPaletteFloating($0) },
                               setSendsAsController: { palette.setSendsControllerDirectly($0) },
                               chooseGamepadProfile: { palette.chooseGamepadProfile($0) })
    }
}
