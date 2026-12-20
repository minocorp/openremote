import QuartzCore
import SwiftUI

struct SessionSurface: View {
    let session: UInt64
    let capture: InputCapture
    @Environment(CoreStore.self) private var store

    var body: some View {
        SurfaceRepresentable(session: session, capture: capture, store: store)
    }
}

#if os(macOS)
import AppKit

private struct SurfaceRepresentable: NSViewRepresentable {
    let session: UInt64
    let capture: InputCapture
    let store: CoreStore

    func makeNSView(context: Context) -> SurfaceView {
        SurfaceView(link: SurfaceLink(session: session, store: store))
    }

    func updateNSView(_ view: SurfaceView, context: Context) {
        view.link.capture = capture
    }

    static func dismantleNSView(_ view: SurfaceView, coordinator: ()) {
        view.link.detach()
    }
}
#else
import UIKit

private struct SurfaceRepresentable: UIViewRepresentable {
    let session: UInt64
    let capture: InputCapture
    let store: CoreStore

    func makeUIView(context: Context) -> SurfaceView {
        SurfaceView(link: SurfaceLink(session: session, store: store))
    }

    func updateUIView(_ view: SurfaceView, context: Context) {
        view.link.capture = capture
    }

    static func dismantleUIView(_ view: SurfaceView, coordinator: ()) {
        view.link.detach()
    }
}
#endif
