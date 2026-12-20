#if os(iOS)
import QuartzCore
import UIKit

final class SurfaceView: UIView, UIKeyInput {
    let link: SurfaceLink
    private let cursor = CursorLayer()
    private var touch: TouchInput?

    override class var layerClass: AnyClass {
        CAMetalLayer.self
    }

    init(link: SurfaceLink) {
        self.link = link
        super.init(frame: .zero)
        isMultipleTouchEnabled = true
        backgroundColor = .clear
        layer.isOpaque = false
        layer.addSublayer(cursor.layer)
        let cursor = cursor
        touch = TouchInput(view: self, link: link) { cursor.move(to: $0) }
    }

    required init?(coder: NSCoder) {
        nil
    }

    override var canBecomeFirstResponder: Bool {
        true
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        CursorRouter.shared.register(self, for: link.session)
        sync()
        if window != nil {
            becomeFirstResponder()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        sync()
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        presses.compactMap(\.key).forEach { link.send(.key(UInt32($0.keyCode.rawValue), down: true)) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        presses.compactMap(\.key).forEach { link.send(.key(UInt32($0.keyCode.rawValue), down: false)) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        presses.compactMap(\.key).forEach { link.send(.key(UInt32($0.keyCode.rawValue), down: false)) }
    }

    var hasText: Bool {
        false
    }

    func insertText(_ text: String) {
        link.send(.text(text))
    }

    func deleteBackward() {
        let backspace = UInt32(UIKeyboardHIDUsage.keyboardDeleteOrBackspace.rawValue)
        link.send(.key(backspace, down: true))
        link.send(.key(backspace, down: false))
    }

    func apply(_ update: CursorUpdate) {
        guard let target = cursor.apply(update) else { return }
        let scale = traitCollection.displayScale
        touch?.warp(to: CGPoint(x: CGFloat(target.x) / scale, y: CGFloat(target.y) / scale))
    }

    private func sync() {
        guard let layer = layer as? CAMetalLayer, window != nil else { return }
        link.update(layer: layer, points: bounds.size, scale: traitCollection.displayScale)
    }
}
#endif
