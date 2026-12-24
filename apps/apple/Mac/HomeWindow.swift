import SwiftUI

struct HomeWindow: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    @Environment(\.appearsActive) private var appearsActive

    var body: some View {
        VStack(spacing: 0) {
            HomeContent(state: store.state)
            Divider()
            ThisMac()
        }
            .frame(minWidth: 480, minHeight: 320)
            .navigationTitle(labels("home.title"))
            .background(WindowReader { CardFrames.shared.window = $0 })
            .onAppear {
                store.state.sessions.map(\.id).forEach(openSession)
                HostPanels.show(store)
                if UserDefaults.standard.bool(forKey: "openSettings") { openSettings() }
            }
            .onChange(of: store.state.host.pairingURL, initial: true) { _, url in
                try? url.write(toFile: "/tmp/pair.txt", atomically: true, encoding: .utf8)
            }
            .onChange(of: store.state.sessions.map(\.id)) { old, new in
                new.filter { !old.contains($0) }.forEach(openSession)
            }
            .onChange(of: appearsActive, initial: true) { _, active in
                store.send(.visibility(appActive: active, homeVisible: active))
            }
            .onDisappear { store.send(.visibility(appActive: appearsActive, homeVisible: false)) }
    }

    private func openSession(_ id: UInt64) {
        openWindow(id: SceneID.session, value: id)
    }
}
