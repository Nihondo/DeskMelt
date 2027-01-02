import DMClient
import DMClientUI
import DMInput
import DMLocalization
import DMProtocol
import SwiftUI

extension StageView {
    /// "Controls Only" (I-72): what is below the fold in two halves takes the whole screen, over the window that takes the input,
    /// whose picture is not shown. On a narrow screen (an iPhone upright) there is no drawn keyboard: the trackpad is large, and
    /// text comes from this device's own keyboard.
    func controlsOnly(_ connection: HostConnection) -> some View {
        GeometryReader { geometry in
            let isNarrow = geometry.size.width < FoldLayout.minimumWidth
            VStack(spacing: 6) {
                HStack(spacing: 2) {
                    Button { stage.leaveControlsOnly() } label: {
                        Label(L10n.text("Leave Headless Mode"), systemImage: "chevron.backward").frame(minWidth: 44, minHeight: 44)
                    }
                    .font(.title3)
                    .accessibilityIdentifier("ControlsClose")
                    ControlTargetMenu(connection: connection, surface: stage.current)
                        .frame(maxWidth: isNarrow ? .infinity : 260, alignment: .leading)
                    Group {
                        RemoteMenuButton(model: stage.menus).frame(minWidth: 44, minHeight: 44)
                        if manager.settings.sharesClipboard { pasteButton.frame(minWidth: 44, minHeight: 44) }
                        optionsButton
                    }
                    .font(.title3)
                    if !isNarrow { controlsRow(isNarrow: false) }
                }
                if isNarrow { HStack(spacing: 2) { controlsRow(isNarrow: true) } }
                controlsPanel(isNarrow: isNarrow)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    // A message that stops the input: nothing around its card works either.
                    .accessibilityHidden(isInputStopped)
                    .overlay { if isInputStopped { Color.black.opacity(0.55).contentShape(Rectangle()).accessibilityHidden(true) } }
                    .overlay { controlsStatus(connection) }
                    .onChange(of: isInputStopped) { if isInputStopped { stage.releaseControls() } }
            }
            .labelStyle(.iconOnly)
            .padding(.top, 4)
        }
        .background(Color(.secondarySystemBackground).ignoresSafeArea())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ControlsOnly")
    }

    /// The kinds of panel and the key palette.
    @ViewBuilder private func controlsRow(isNarrow: Bool) -> some View {
        HStack(spacing: 2) { StageInputButtons(stage: stage, buttons: StageInputState.buttons(hasHalves: true, width: 0), hasKeyboard: !isNarrow) }
            .padding(.leading, isNarrow ? 8 : 0)
        paletteRow
    }

    @ViewBuilder private func controlsPanel(isNarrow: Bool) -> some View {
        if let surface = stage.current {
            switch stage.deckPanel {
            case .keyboard:
                if isNarrow {
                    DeckTrackpadPanel(surface: surface)
                } else {
                    DeckKeyboardPanel(stage: stage, surface: surface, layout: screenKeyboardLayout(isWindowsServer: surface.serverPlatform == .windows))
                }
            case .gamepad:
                VirtualGamepadOverlay(stage: stage, hasOwnArea: true)
            case .text:
                VStack(spacing: 6) {
                    textInputBar(showsPalette: false)
                        .onDisappear { DispatchQueue.main.async { stage.keySurface?.keyInputModeChanged() } }
                    DeckTrackpadPanel(surface: surface)
                }
            }
        } else {
            Color.clear
        }
    }

    /// The window's message, or that there is no window yet.
    @ViewBuilder private func controlsStatus(_ connection: HostConnection) -> some View {
        if let surface = stage.current {
            SurfaceStatus(surface: surface) { unlock($0) }
        } else if case .reconnecting = connection.state {
            StatusOverlay(text: WindowStatus.reconnecting.message, kind: .reconnecting).padding(24)
        } else if let error = connection.lastError {
            StatusOverlay(text: error, kind: .other).padding(24)
        } else {
            ProgressView().controlSize(.large)
        }
    }
}

/// What the controls work on: what another device shows, or the entire screen without one (Automatic), or a window or screen
/// chosen here.
private struct ControlTargetMenu: View {
    let connection: HostConnection
    let surface: RemoteSurface?

    var body: some View {
        let choice = connection.controls?.choice ?? .automatic
        // A dialog or a settings window is reached through its window, so it is none to choose.
        let children = connection.childWindowIDs
        Menu {
            row(L10n.text("Automatic"), image: "wand.and.stars", choice: .automatic, current: choice)
            Section {
                ForEach(connection.windows.filter(\.isDisplay)) { row(name(of: $0), image: "display", choice: .window($0.windowID), current: choice) }
            }
            Section {
                ForEach(connection.sortedWindows(connection.windows.filter { !$0.isDisplay && !children.contains($0.windowID) })) {
                    row(name(of: $0), image: "macwindow", choice: .window($0.windowID), current: choice)
                }
            }
        } label: {
            HStack(spacing: 6) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(surface?.title ?? L10n.text("Headless Mode")).font(.headline)
                    Text(subtitle(isAutomatic: choice == .automatic)).font(.caption).foregroundStyle(.secondary)
                }
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .bold)).foregroundStyle(.secondary).accessibilityHidden(true)
            }
            .lineLimit(1)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .menuOrder(.fixed)
        .tint(.primary)
        .disabled(connection.state != .connected)
        .accessibilityLabel(L10n.text("Window to Control"))
        .accessibilityValue((surface?.title ?? "") + " — " + subtitle(isAutomatic: choice == .automatic))
        .accessibilityIdentifier("ControlTarget")
    }

    private func row(_ title: String, image: String, choice: ControlFollow.Choice, current: ControlFollow.Choice) -> some View {
        Button { connection.chooseControlled(choice) } label: { Label(title, systemImage: choice == current ? "checkmark" : image) }
    }

    private func name(of window: WindowInfo) -> String {
        window.title.isEmpty ? window.appName : "\(window.title) — \(window.appName)"
    }

    private func subtitle(isAutomatic: Bool) -> String {
        [isAutomatic ? L10n.text("Automatic") : surface?.appSurface.remoteWindow.appName, connection.displayName].compactMap { $0 }.joined(separator: " — ")
    }
}

/// A trackpad with the mouse's buttons and wheel, without a keyboard.
struct DeckTrackpadPanel: View {
    let surface: RemoteSurface

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                DeckTrackpad(canvas: surface.canvas)
                DeckMouseControl(kind: .wheel, canvas: surface.canvas).frame(width: 48)
            }
            HStack(spacing: 8) {
                DeckMouseControl(kind: .button(.left), canvas: surface.canvas)
                DeckMouseControl(kind: .button(.right), canvas: surface.canvas)
            }
            .frame(height: 64)
        }
        .padding(.horizontal, 8)
        .padding(.bottom, 8)
        .defersSystemGestures(on: .bottom)
    }
}
