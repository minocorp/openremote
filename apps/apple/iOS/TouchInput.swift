import UIKit

@MainActor
final class TouchInput: NSObject, UIPointerInteractionDelegate {
    private let link: SurfaceLink
    private let moved: (CGPoint) -> Void
    private weak var view: UIView?
    private var pointer = CGPoint.zero {
        didSet { moved(pointer) }
    }
    private var lastPan = CGPoint.zero
    private var lastScroll = CGPoint.zero

    init(view: UIView, link: SurfaceLink, moved: @escaping (CGPoint) -> Void) {
        self.view = view
        self.link = link
        self.moved = moved
        super.init()
        let move = UIPanGestureRecognizer(target: self, action: #selector(move(_:)))
        move.maximumNumberOfTouches = 1
        let scroll = UIPanGestureRecognizer(target: self, action: #selector(scroll(_:)))
        scroll.minimumNumberOfTouches = 2
        let click = UITapGestureRecognizer(target: self, action: #selector(click(_:)))
        let secondary = UITapGestureRecognizer(target: self, action: #selector(secondaryClick(_:)))
        secondary.numberOfTouchesRequired = 2
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hover(_:)))
        [move, scroll, click, secondary, hover].forEach(view.addGestureRecognizer)
        view.addInteraction(UIPointerInteraction(delegate: self))
    }

    func warp(to point: CGPoint) {
        pointer = point
    }

    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        .hidden()
    }

    @objc private func move(_ gesture: UIPanGestureRecognizer) {
        guard let view else { return }
        let translation = gesture.translation(in: view)
        if gesture.state == .began {
            lastPan = .zero
        }
        pointer = clamped(
            CGPoint(x: pointer.x + translation.x - lastPan.x, y: pointer.y + translation.y - lastPan.y),
            in: view.bounds
        )
        lastPan = translation
        link.send(.pointer(pixels(pointer)))
    }

    @objc private func scroll(_ gesture: UIPanGestureRecognizer) {
        guard let view else { return }
        let translation = gesture.translation(in: view)
        if gesture.state == .began {
            lastScroll = .zero
        }
        let delta = CGPoint(x: translation.x - lastScroll.x, y: translation.y - lastScroll.y)
        lastScroll = translation
        link.send(
            .scroll(dx: delta.x, dy: delta.y, unit: .pixel, phase: Self.phase(gesture.state), at: pixels(pointer))
        )
    }

    @objc private func click(_ gesture: UITapGestureRecognizer) {
        press(.left)
    }

    @objc private func secondaryClick(_ gesture: UITapGestureRecognizer) {
        press(.right)
    }

    @objc private func hover(_ gesture: UIHoverGestureRecognizer) {
        guard let view else { return }
        pointer = gesture.location(in: view)
        link.send(.pointer(pixels(pointer)))
    }

    private func press(_ button: Openremote_Wire_V1_ButtonKind) {
        link.send(.button(button, down: true, at: pixels(pointer)))
        link.send(.button(button, down: false, at: pixels(pointer)))
    }

    private func pixels(_ point: CGPoint) -> CGPoint {
        InputCollector.pixels(point, scale: view?.traitCollection.displayScale ?? 1)
    }

    private func clamped(_ point: CGPoint, in bounds: CGRect) -> CGPoint {
        CGPoint(x: min(max(point.x, bounds.minX), bounds.maxX), y: min(max(point.y, bounds.minY), bounds.maxY))
    }

    static func phase(_ state: UIGestureRecognizer.State) -> Openremote_Wire_V1_ScrollPhase {
        switch state {
        case .began: .began
        case .changed: .changed
        case .ended, .cancelled, .failed: .ended
        case .possible: .unspecified
        @unknown default: .unspecified
        }
    }
}
