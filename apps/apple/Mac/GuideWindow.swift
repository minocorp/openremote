import SwiftUI

struct GuideWindow: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Tokens.Space.xl) {
            GuideView(guide: store.state.guide)
            Button(labels("common.close")) { dismiss() }
                .keyboardShortcut(.defaultAction)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .padding(Tokens.Space.xl)
        .frame(width: 420)
        .onDisappear { store.send(.closeGuide) }
    }
}

struct GuideOpener: ViewModifier {
    let key: String
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content.onChange(of: key) { _, key in
            if !key.isEmpty {
                openWindow(id: SceneID.guide)
            }
        }
    }
}
