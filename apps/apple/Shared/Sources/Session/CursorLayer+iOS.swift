#if os(iOS)
import ImageIO
import QuartzCore

@MainActor
final class CursorLayer {
    let layer = CALayer()
    private var shapes: [UInt64: CursorImage] = [:]
    private var current: CursorImage?
    private var position = CGPoint.zero

    init() {
        layer.isHidden = true
        layer.zPosition = 1
        layer.actions = ["position": NSNull(), "bounds": NSNull(), "contents": NSNull(), "hidden": NSNull()]
    }

    func apply(_ update: CursorUpdate) -> SurfacePoint? {
        switch update.update {
        case .shape(let shape):
            shapes[shape.id] = CursorImage(shape)
        case .set(let set):
            current = set.visible ? shapes[set.id] : nil
            redraw()
        case .moved(let target):
            return target
        case nil:
            break
        }
        return nil
    }

    func move(to point: CGPoint) {
        position = point
        redraw()
    }

    private func redraw() {
        layer.isHidden = current == nil
        guard let current else { return }
        layer.contents = current.image
        layer.frame = CGRect(
            origin: CGPoint(x: position.x - current.hotspot.x, y: position.y - current.hotspot.y),
            size: current.size
        )
    }
}

struct CursorImage: Equatable {
    let image: CGImage
    let size: CGSize
    let hotspot: CGPoint

    init?(_ shape: Openremote_Wire_V1_CursorShape) {
        guard let source = CGImageSourceCreateWithData(shape.png as CFData, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return nil }
        let scale = max(CGFloat(shape.scaleMilli) / 1000, 1)
        self.image = image
        size = CGSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale)
        hotspot = CGPoint(x: CGFloat(shape.hotspotX) / scale, y: CGFloat(shape.hotspotY) / scale)
    }
}
#endif
