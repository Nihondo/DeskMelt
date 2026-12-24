import DMClient
import DMLocalization
import SwiftUI

/// The open remote windows, by server and app. Choosing one puts it on the stage; swiping stops viewing it.
struct WindowSwitcherView: View {
    let stage: WindowStage
    let dismiss: () -> Void

    var body: some View {
        NavigationStack {
            List {
                ForEach(groups, id: \.key) { group in
                    Section(group.title) {
                        ForEach(group.surfaces) { surface in
                            row(surface)
                        }
                    }
                }
            }
            .navigationTitle(L10n.text("Windows"))
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private func row(_ surface: RemoteSurface) -> some View {
        Button {
            stage.show(surface)
            dismiss()
        } label: {
            HStack {
                Text(surface.title)
                    .lineLimit(1)
                Spacer()
                if surface === stage.current {
                    Image(systemName: "checkmark")
                        .foregroundStyle(.tint)
                }
            }
        }
        .tint(.primary)
        .swipeActions {
            Button(L10n.text("Stop Viewing"), role: .destructive) { surface.close() }
        }
    }

    private struct Group {
        let key: String
        let title: String
        let surfaces: [RemoteSurface]
    }

    /// One section per remote app (the same app on two servers is two apps), in the order windows were opened.
    private var groups: [Group] {
        var groups: [Group] = []
        for surface in stage.surfaces {
            // A child on a stage of its own is listed with its window's app.
            let app = RemoteAppID(hostKey: surface.hostKey, window: surface.appSurface.remoteWindow)
            if let index = groups.firstIndex(where: { $0.key == app.stableKey }) {
                groups[index] = Group(key: app.stableKey, title: groups[index].title, surfaces: groups[index].surfaces + [surface])
            } else {
                groups.append(Group(key: app.stableKey, title: "\(surface.appSurface.remoteWindow.appName) — \(surface.hostName)",
                                    surfaces: [surface]))
            }
        }
        return groups
    }
}
