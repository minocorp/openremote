import AppKit
import SwiftUI

struct HostMenu: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let state = store.state
        if state.hosting.indicator == .connected {
            Text(verbatim: state.hosting.activity)
            Button(labels("host.end")) { store.send(.stopRemoteSession) }
            Divider()
        }
        Toggle(labels("settings.allow_remote_access"), isOn: HostBinding.enabled(store))
        if state.setup.steps.contains(where: { !$0.done }) {
            Button { openWindow(id: SceneID.home) } label: { Text(verbatim: "남은 설정 마치기…") }
        }
        Divider()
        Button(labels("host.open")) {
            openWindow(id: SceneID.home)
            NSApp.activate()
        }
        SettingsLink {
            Text(verbatim: labels("host.settings"))
        }
        Divider()
        Button(labels("host.quit")) { NSApp.terminate(nil) }
    }
}

struct HostMenuIcon: View {
    let indicator: HostIndicator
    let activity: String

    var body: some View {
        Image(systemName: Self.symbol(indicator))
            .accessibilityLabel(activity)
    }

    static func symbol(_ indicator: HostIndicator) -> String {
        indicator == .connected ? "rectangle.inset.filled.and.person.filled" : "display"
    }
}

#Preview("Host in a session") {
    let store = CoreFactory.preview("host-session")
    HostMenu()
        .environment(store)
}
