import SwiftUI

struct SessionView: View {
    let id: UInt64
    @Environment(CoreStore.self) private var store
    @State private var capsuleShown: Bool
    @State private var last: Session?

    init(id: UInt64, capsuleShown: Bool = false) {
        self.id = id
        _capsuleShown = State(initialValue: capsuleShown)
    }

    var body: some View {
        if let session = store.state.session(id) ?? last {
            SessionScreen(session: session)
                .ignoresSafeArea()
                .overlay(alignment: .top) {
                    if capsuleShown {
                        SessionCapsule(session: session, showsPaste: true)
                            .padding(.top, Tokens.Space.s)
                            .transition(.move(edge: .top).combined(with: .opacity))
                    }
                }
                .simultaneousGesture(edgeSwipe)
                .defersSystemGestures(on: .top)
                .statusBarHidden()
                .persistentSystemOverlays(.hidden)
                .onChange(of: store.state.session(id), initial: true) { _, listed in
                    if let listed {
                        last = listed
                    }
                }
        }
    }

    private var edgeSwipe: some Gesture {
        DragGesture(minimumDistance: Tokens.Space.xl)
            .onEnded { drag in
                guard drag.startLocation.y <= Tokens.Space.xxl else { return }
                withAnimation(.easeOut(duration: Tokens.Motion.Capsule.duration)) {
                    capsuleShown = drag.translation.height > 0
                }
            }
    }
}

#Preview("Session") {
    let store = CoreFactory.preview("session-streaming")
    SessionView(id: 7, capsuleShown: true)
        .environment(store)
}
