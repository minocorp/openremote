import SwiftUI

struct HomeWindow: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.openWindow) private var openWindow
    @Environment(\.appearsActive) private var appearsActive
    @State private var adding = false

    var body: some View {
        HomeContent(state: store.state)
            .frame(minWidth: 480, minHeight: 320)
            .navigationTitle(labels("home.title"))
            .background(WindowReader { CardFrames.shared.window = $0 })
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        adding = true
                    } label: {
                        Label(labels("home.add"), systemImage: "plus")
                    }
                    .popover(isPresented: $adding, arrowEdge: .bottom) {
                        HiddenMachineList(hidden: store.state.hiddenMachines)
                            .padding(Tokens.Space.l)
                            .frame(width: 320)
                    }
                }
            }
            .onAppear { store.state.sessions.map(\.id).forEach(openSession) }
            .onChange(of: store.state.setup.askHosting, initial: true) { _, ask in
                if ask {
                    openWindow(id: SceneID.onboarding)
                }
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
