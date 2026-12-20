import QuartzCore

@MainActor
final class SurfaceLink {
    let session: UInt64
    let store: CoreStore
    var capture = InputCapture.unspecified
    private var attached = false

    init(session: UInt64, store: CoreStore) {
        self.session = session
        self.store = store
    }

    func update(layer: CAMetalLayer, points: CGSize, scale: CGFloat) {
        let size = SurfaceSize(points: points, scale: scale)
        layer.contentsScale = scale
        layer.drawableSize = CGSize(width: CGFloat(size.width), height: CGFloat(size.height))
        if attached {
            store.resizeSurface(of: session, to: size)
        } else {
            attached = store.attachSurface(layer, to: session, size: size)
        }
    }

    func detach() {
        guard attached else { return }
        store.detachSurface(of: session)
        attached = false
    }

    var takesInput: Bool {
        capture != .unspecified
    }

    func send(_ input: Input) {
        guard takesInput else { return }
        store.send(input, to: session)
    }

    func release() {
        store.send(.releaseAll(), to: session)
    }
}
