#if os(macOS)
import AppKit
import QuartzCore

final class SurfaceView: NSView {
    let link: SurfaceLink
    let cursor = CursorController()
    private var monitor: Any?

    init(link: SurfaceLink) {
        self.link = link
        super.init(frame: .zero)
        wantsLayer = true
    }

    required init?(coder: NSCoder) {
        nil
    }

    override func makeBackingLayer() -> CALayer {
        let layer = CAMetalLayer()
        layer.isOpaque = false
        return layer
    }

    override var isFlipped: Bool {
        true
    }

    override var acceptsFirstResponder: Bool {
        true
    }

    override func layout() {
        super.layout()
        sync()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        sync()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        CursorRouter.shared.register(self, for: link.session)
        sync()
        window?.makeFirstResponder(self)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(rect: .zero, options: [.activeInKeyWindow, .inVisibleRect, .mouseMoved], owner: self)
        )
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: cursor.current)
    }

    override func becomeFirstResponder() -> Bool {
        startCapturing()
        return true
    }

    override func resignFirstResponder() -> Bool {
        stopCapturing()
        link.release()
        return true
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        link.send(.button(.left, down: true, at: point(event)))
    }

    override func mouseUp(with event: NSEvent) {
        link.send(.button(.left, down: false, at: point(event)))
    }

    override func rightMouseDown(with event: NSEvent) {
        link.send(.button(.right, down: true, at: point(event)))
    }

    override func rightMouseUp(with event: NSEvent) {
        link.send(.button(.right, down: false, at: point(event)))
    }

    override func otherMouseDown(with event: NSEvent) {
        link.send(.button(InputCollector.button(number: event.buttonNumber), down: true, at: point(event)))
    }

    override func otherMouseUp(with event: NSEvent) {
        link.send(.button(InputCollector.button(number: event.buttonNumber), down: false, at: point(event)))
    }

    override func mouseMoved(with event: NSEvent) {
        link.send(.pointer(point(event)))
    }

    override func mouseDragged(with event: NSEvent) {
        link.send(.pointer(point(event)))
    }

    override func rightMouseDragged(with event: NSEvent) {
        link.send(.pointer(point(event)))
    }

    override func otherMouseDragged(with event: NSEvent) {
        link.send(.pointer(point(event)))
    }

    override func scrollWheel(with event: NSEvent) {
        link.send(
            .scroll(
                dx: event.scrollingDeltaX,
                dy: event.scrollingDeltaY,
                unit: event.hasPreciseScrollingDeltas ? .pixel : .line,
                phase: MacInput.phase(event.phase, momentum: event.momentumPhase),
                at: point(event)
            )
        )
    }

    func apply(_ update: CursorUpdate) {
        guard cursor.apply(update) else { return }
        window?.invalidateCursorRects(for: self)
        if case .moved(let target) = update.update {
            warp(to: target)
        }
    }

    private var scale: CGFloat {
        window?.backingScaleFactor ?? 1
    }

    private func sync() {
        guard let layer = layer as? CAMetalLayer, window != nil else { return }
        link.update(layer: layer, points: bounds.size, scale: scale)
    }

    private func point(_ event: NSEvent) -> CGPoint {
        InputCollector.pixels(convert(event.locationInWindow, from: nil), scale: scale)
    }

    private func warp(to target: SurfacePoint) {
        guard let window, let screen = NSScreen.screens.first else { return }
        let local = CGPoint(x: CGFloat(target.x) / scale, y: CGFloat(target.y) / scale)
        let global = window.convertPoint(toScreen: convert(local, to: nil))
        CGWarpMouseCursorPosition(CGPoint(x: global.x, y: screen.frame.height - global.y))
    }

    private func startCapturing() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
            guard let self, self.capture(event) else { return event }
            return nil
        }
    }

    private func stopCapturing() {
        if let monitor {
            NSEvent.removeMonitor(monitor)
        }
        monitor = nil
    }

    private func capture(_ event: NSEvent) -> Bool {
        guard link.takesInput, event.window === window, window?.firstResponder === self else { return false }
        switch event.type {
        case .keyDown:
            link.send(.key(UInt32(event.keyCode), down: true, repeating: event.isARepeat))
        case .keyUp:
            link.send(.key(UInt32(event.keyCode), down: false))
        case .flagsChanged:
            link.send(.key(UInt32(event.keyCode), down: MacInput.isDown(code: event.keyCode, flags: event.modifierFlags)))
        default:
            return false
        }
        return true
    }
}

enum MacInput {
    static func isDown(code: UInt16, flags: NSEvent.ModifierFlags) -> Bool {
        let flag: NSEvent.ModifierFlags =
            switch code {
            case 0x37, 0x36: .command
            case 0x38, 0x3C: .shift
            case 0x3A, 0x3D: .option
            case 0x3B, 0x3E: .control
            case 0x39: .capsLock
            case 0x3F: .function
            default: []
            }
        return !flag.isEmpty && flags.contains(flag)
    }

    static func phase(_ phase: NSEvent.Phase, momentum: NSEvent.Phase) -> Openremote_Wire_V1_ScrollPhase {
        if momentum.contains(.began) { return .momentumBegan }
        if momentum.contains(.changed) { return .momentumChanged }
        if momentum.contains(.ended) || momentum.contains(.cancelled) { return .momentumEnded }
        if phase.contains(.began) || phase.contains(.mayBegin) { return .began }
        if phase.contains(.changed) { return .changed }
        if phase.contains(.ended) || phase.contains(.cancelled) { return .ended }
        return .unspecified
    }
}
#endif
