import SwiftUI

@main
struct OpenRemoteApp: App {
    @State private var known: Set<String>?
    @State private var store: CoreStore

    init() {
        let store = CoreFactory.makeStore()
        store.onOpenURL = { link in
            guard let url = URL(string: link) else { return }
            UIApplication.shared.open(url)
        }
        store.onNotice = NoticePoster(store: store).post
        store.onCursor = { CursorRouter.shared.route($0) }
        store.start()
        _store = State(initialValue: store)
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .labelLanguage(store.state.language)
                .onOpenURL { store.send(.pair($0.absoluteString)); known = Set(store.state.machines.map(\.id)) }
                .onChange(of: store.state.machines) { _, machines in
                    guard let before = known, let added = machines.first(where: { !before.contains($0.id) }), added.hasPrimaryAction else { return }
                    known = nil
                    store.send(added.primaryAction)
                }
        }
    }
}

struct SessionID: Identifiable, Hashable {
    let id: UInt64
    let machine: String
}

struct RootView: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.scenePhase) private var scenePhase
    @Namespace private var zoom
    @State private var shown: SessionID?

    var body: some View {
        NavigationStack {
            HomeView()
        }
        .environment(\.zoomNamespace, zoom)
        .fullScreenCover(item: active) { session in
            SessionView(id: session.id)
                .navigationTransition(.zoom(sourceID: session.machine, in: zoom))
                .interactiveDismissDisabled()
        }
        .onChange(of: store.state.sessions.first?.id, initial: true) { _, _ in
            if let now = store.state.sessions.first { shown = SessionID(id: now.id, machine: now.machine) }
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            let foreground = phase == .active
            store.send(.visibility(appActive: foreground, homeVisible: foreground && active.wrappedValue == nil))
        }
    }

    private var active: Binding<SessionID?> {
        Binding(
            get: {
                if let now = store.state.sessions.first { return SessionID(id: now.id, machine: now.machine) }
                guard let shown, store.state.machines.first(where: { $0.id == shown.machine })?.hasEnding == true else { return nil }
                return shown
            },
            set: { _ in }
        )
    }
}
