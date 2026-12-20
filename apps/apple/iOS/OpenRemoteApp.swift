import SwiftUI

@main
struct OpenRemoteApp: App {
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
                .onOpenURL { store.send(.pair($0.absoluteString)) }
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

    var body: some View {
        NavigationStack {
            HomeView()
        }
        .environment(\.zoomNamespace, zoom)
        .fullScreenCover(item: active) { session in
            SessionView(id: session.id)
                .navigationTransition(.zoom(sourceID: session.machine, in: zoom))
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            let foreground = phase == .active
            store.send(.visibility(appActive: foreground, homeVisible: foreground && active.wrappedValue == nil))
        }
    }

    private var active: Binding<SessionID?> {
        Binding(
            get: { store.state.sessions.first.map { SessionID(id: $0.id, machine: $0.machine) } },
            set: { _ in }
        )
    }
}
