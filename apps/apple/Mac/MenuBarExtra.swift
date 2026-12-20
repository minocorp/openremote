import AppKit
import SwiftUI

struct HostMenu: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let state = store.state
        VStack(alignment: .leading, spacing: Tokens.Space.m) {
            HostActivity(activity: state.hosting.activity, indicator: state.hosting.indicator)
            ForEach(state.approvals, id: \.key) { pending in
                ApprovalPanel(key: pending.key, approval: pending.approval)
            }
            Toggle(labels("settings.allow_remote_access"), isOn: HostBinding.enabled(store))
            if !state.hosting.readiness.isEmpty {
                Text(verbatim: state.hosting.readiness)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Divider()
            Button(labels("host.open")) {
                openWindow(id: SceneID.home)
                NSApp.activate()
            }
            SettingsLink {
                Text(verbatim: labels("host.settings"))
            }
            Button(labels("host.quit")) { NSApp.terminate(nil) }
        }
        .buttonStyle(.borderless)
        .padding(Tokens.Space.l)
        .frame(width: 300)
    }
}

private struct HostActivity: View {
    let activity: String
    let indicator: HostIndicator
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.m) {
            Text(verbatim: activity)
                .font(.headline)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if indicator == .connected {
                Button(labels("host.end")) { store.send(.stopRemoteSession) }
            }
        }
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
