#if os(macOS)
import AppKit

@MainActor
final class CursorController {
    private(set) var current = NSCursor.arrow
    private var shapes: [UInt64: NSCursor] = [:]
    private let hidden = NSCursor(image: NSImage(size: NSSize(width: 1, height: 1)), hotSpot: .zero)

    func apply(_ update: CursorUpdate) -> Bool {
        switch update.update {
        case .shape(let shape):
            shapes[shape.id] = Self.cursor(from: shape)
            return false
        case .set(let set):
            current = set.visible ? shapes[set.id] ?? .arrow : hidden
            return true
        case .moved:
            return true
        case nil:
            return false
        }
    }

    private static func cursor(from shape: Openremote_Wire_V1_CursorShape) -> NSCursor? {
        guard let image = NSImage(data: shape.png) else { return nil }
        let scale = max(CGFloat(shape.scaleMilli) / 1000, 1)
        let size = NSSize(width: image.size.width / scale, height: image.size.height / scale)
        image.size = size
        return NSCursor(image: image, hotSpot: NSPoint(x: CGFloat(shape.hotspotX) / scale, y: CGFloat(shape.hotspotY) / scale))
    }
}
#endif

@MainActor
final class CursorRouter {
    static let shared = CursorRouter()
    private var views: [UInt64: WeakSurface] = [:]

    func register(_ view: SurfaceView, for session: UInt64) {
        views[session] = WeakSurface(view: view)
    }

    func route(_ update: CursorUpdate) {
        views[update.session]?.view?.apply(update)
    }
}

private struct WeakSurface {
    weak var view: SurfaceView?
}
