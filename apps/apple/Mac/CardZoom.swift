import AppKit
import SwiftUI

@MainActor
final class CardFrames {
    static let shared = CardFrames()
    weak var window: NSWindow?
    private var frames: [String: CGRect] = [:]

    func record(_ frame: CGRect, for machine: String) {
        frames[machine] = frame
    }

    func screenFrame(of machine: String) -> NSRect? {
        guard let window, window.isVisible, let content = window.contentView, let frame = frames[machine] else {
            return nil
        }
        let local = NSRect(x: frame.minX, y: content.bounds.height - frame.maxY, width: frame.width, height: frame.height)
        return window.convertToScreen(local)
    }
}

@MainActor
enum CardZoom {
    static func open(_ window: NSWindow, from machine: String) {
        guard let card = CardFrames.shared.screenFrame(of: machine), animates else { return }
        let target = window.frame
        window.setFrame(card, display: false)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Tokens.Motion.Open.duration
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            window.animator().setFrame(target, display: true)
        }
    }

    static func close(_ window: NSWindow, to machine: String, then finish: @escaping @MainActor () -> Void) {
        guard let card = CardFrames.shared.screenFrame(of: machine), animates else {
            finish()
            return
        }
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Tokens.Motion.Open.duration
            context.timingFunction = CAMediaTimingFunction(name: .easeIn)
            window.animator().setFrame(card, display: true)
            window.animator().alphaValue = 0
        } completionHandler: {
            MainActor.assumeIsolated { finish() }
        }
    }

    private static var animates: Bool {
        !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }
}

struct WindowReader: NSViewRepresentable {
    let found: @MainActor (NSWindow) -> Void

    func makeNSView(context: Context) -> WindowProbe {
        WindowProbe(found: found)
    }

    func updateNSView(_ view: WindowProbe, context: Context) {}
}

final class WindowProbe: NSView {
    private let found: @MainActor (NSWindow) -> Void

    init(found: @escaping @MainActor (NSWindow) -> Void) {
        self.found = found
        super.init(frame: .zero)
    }

    required init?(coder: NSCoder) {
        nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            found(window)
        }
    }
}
