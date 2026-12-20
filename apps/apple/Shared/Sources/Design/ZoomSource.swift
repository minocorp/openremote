import SwiftUI

extension EnvironmentValues {
    @Entry var zoomNamespace: Namespace.ID?
}

struct ZoomSource: ViewModifier {
    let machine: String
    @Environment(\.zoomNamespace) private var namespace

    func body(content: Content) -> some View {
        #if os(iOS)
        if let namespace {
            content.matchedTransitionSource(id: machine, in: namespace)
        } else {
            content
        }
        #else
        content.onGeometryChange(for: CGRect.self) { proxy in
            proxy.frame(in: .global)
        } action: { frame in
            CardFrames.shared.record(frame, for: machine)
        }
        #endif
    }
}
