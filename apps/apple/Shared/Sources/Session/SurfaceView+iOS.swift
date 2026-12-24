#if os(iOS)
import QuartzCore
import UIKit

final class SurfaceView: UIView, UIKeyInput {
    let link: SurfaceLink
    private let cursor = CursorLayer()
    var showsCursor = false {
        didSet { cursor.layer.opacity = showsCursor ? 1 : 0 }
    }

    func moveCursor(to point: CGPoint) {
        cursor.move(to: point)
    }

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
        cursor.layer.opacity = 0
    }

    required init?(coder: NSCoder) {
        nil
    }

    override var inputAccessoryView: UIView? {
        KeyRow.view
    }

    var typing = false

    func type(_ on: Bool) {
        typing = on
        if on { becomeFirstResponder() } else { resignFirstResponder() }
    }

    override var canBecomeFirstResponder: Bool {
        typing
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        CursorRouter.shared.register(self, for: link.session)
        sync()
        if window != nil {
            SoftKeyboard.surface = self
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
        if text == "\n" { return press(.keyboardReturnOrEnter) }
        if KeyRowModel.shared.active, let usage = Self.usage(text) { return press(usage) }
        link.send(.text(text))
    }

    func deleteBackward() {
        press(.keyboardDeleteOrBackspace)
    }

    func press(_ usage: UIKeyboardHIDUsage) {
        let held = KeyRowModel.shared.take()
        held.forEach { link.send(.key(UInt32($0.rawValue), down: true)) }
        link.send(.key(UInt32(usage.rawValue), down: true))
        link.send(.key(UInt32(usage.rawValue), down: false))
        held.reversed().forEach { link.send(.key(UInt32($0.rawValue), down: false)) }
    }

    private static func usage(_ text: String) -> UIKeyboardHIDUsage? {
        let jamo = Array("ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡ"), latin = Array("qwertyuiopasdfghjklzxcvbnm")
        let text = text.first.flatMap { jamo.firstIndex(of: $0) }.map { String(latin[$0]) } ?? text
        guard text.count == 1, let c = text.lowercased().unicodeScalars.first else { return nil }
        if ("a"..."z").contains(c) { return UIKeyboardHIDUsage(rawValue: 4 + Int(c.value) - 97) }
        if ("1"..."9").contains(c) { return UIKeyboardHIDUsage(rawValue: 30 + Int(c.value) - 49) }
        return [" ": .keyboardSpacebar, "0": .keyboard0, ",": .keyboardComma, ".": .keyboardPeriod, "/": .keyboardSlash][text]
    }

    func apply(_ update: CursorUpdate) {
        _ = cursor.apply(update)
    }

    private func sync() {
        guard let layer = layer as? CAMetalLayer, window != nil else { return }
        link.update(layer: layer, points: bounds.size, scale: traitCollection.displayScale)
    }
}
#endif
