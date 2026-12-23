import SwiftUI

struct GuideSheet: ViewModifier {
    let shown: Bool
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    func body(content: Content) -> some View {
        content.sheet(item: opened) { opened in
            NavigationStack {
                ScrollView {
                    GuideView(guide: opened.guide)
                        .padding(Tokens.Space.xl)
                }
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(labels("common.close")) { store.send(.closeGuide) }
                    }
                }
            }
            .presentationDetents([.medium, .large])
        }
    }

    private var opened: Binding<OpenedGuide?> {
        Binding(
            get: { shown && store.state.hasGuide ? OpenedGuide(guide: store.state.guide) : nil },
            set: { opened in
                if opened == nil {
                    store.send(.closeGuide)
                }
            }
        )
    }
}

private struct OpenedGuide: Identifiable {
    let guide: Guide

    var id: String {
        guide.key
    }
}
