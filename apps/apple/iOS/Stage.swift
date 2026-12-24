import SwiftUI
import UIKit

@MainActor
@Observable
final class Zoom {
    static let shared = Zoom()
    var on = false
    var panel = false
    @ObservationIgnored weak var stage: TouchStage?

    func reset() {
        stage?.unzoom()
    }
}

struct Stage: UIViewRepresentable {
    let session: UInt64
    let capture: InputCapture
    let desktop: CGSize
    let covered: CGFloat
    let caret: CGRect?
    let trackpad: Bool
    @Environment(CoreStore.self) private var store

    func makeUIView(context: Context) -> TouchStage {
        TouchStage(link: SurfaceLink(session: session, store: store))
    }

    func updateUIView(_ view: TouchStage, context: Context) {
        view.link.capture = capture
        view.trackpad = trackpad
        view.show(desktop: desktop, covered: covered, caret: caret)
    }

    static func dismantleUIView(_ view: TouchStage, coordinator: ()) {
        view.link.detach()
    }
}

final class TouchStage: UIView, UIGestureRecognizerDelegate {
    let link: SurfaceLink
    private let surface: SurfaceView
    private var desktop = CGSize(width: 1440, height: 900)
    private var covered: CGFloat = 0
    private var caret: CGRect?
    private var zoom: CGFloat = 1 {
        didSet { if (zoom > 1.01) != Zoom.shared.on { Zoom.shared.on = zoom > 1.01 } }
    }

    func unzoom() {
        zoom = 1
        pan = .zero
        UIView.animate(withDuration: 0.25) { self.place() }
    }
    private var pan = CGPoint.zero
    private var pinchStart: (zoom: CGFloat, unit: CGPoint) = (1, .zero)
    private var held: CGPoint?
    private var typed = false
    private var settle: Task<Void, Never>?
    private var dragging = false
    private var lastPan = CGPoint.zero
    private var coast: Coast?
    private var scrollAt = CGPoint.zero
    private var cursor = CGPoint(x: 0.5, y: 0.4)
    var trackpad = false {
        didSet { surface.showsCursor = trackpad }
    }
    private let bump = UIImpactFeedbackGenerator(style: .medium)

    init(link: SurfaceLink) {
        self.link = link
        surface = SurfaceView(link: link)
        super.init(frame: .zero)
        clipsToBounds = true
        isMultipleTouchEnabled = true
        surface.isUserInteractionEnabled = false
        addSubview(surface)
        let one = UIPanGestureRecognizer(target: self, action: #selector(slide(_:)))
        one.maximumNumberOfTouches = 1
        let two = UIPanGestureRecognizer(target: self, action: #selector(twoFingers(_:)))
        two.minimumNumberOfTouches = 2
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(pinch(_:)))
        let tap = UITapGestureRecognizer(target: self, action: #selector(tap(_:)))
        let secondary = UITapGestureRecognizer(target: self, action: #selector(secondary(_:)))
        secondary.numberOfTouchesRequired = 2
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(hold(_:)))
        hold.minimumPressDuration = 0.45
        secondary.require(toFail: pinch)
        [one, two, pinch, tap, secondary, hold].forEach {
            $0.delegate = self
            addGestureRecognizer($0)
        }
    }

    required init?(coder: NSCoder) {
        nil
    }

    func gestureRecognizer(_ a: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith b: UIGestureRecognizer) -> Bool {
        a is UIPinchGestureRecognizer || b is UIPinchGestureRecognizer
    }

    func show(desktop: CGSize, covered: CGFloat, caret: CGRect?) {
        let moved = covered != self.covered || caret != self.caret
        let reshaped = desktop != self.desktop
        (self.desktop, self.covered, self.caret) = (desktop, covered, caret)
        if reshaped {
            place()
        } else if moved {
            UIView.animate(withDuration: 0.3, delay: 0, options: [.curveEaseOut, .beginFromCurrentState]) { self.place() }
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        Zoom.shared.stage = self
        place()
    }

    private let finger: UIView = {
        let dot = UIView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
        dot.backgroundColor = UIColor(white: 0.5, alpha: 0.4)
        dot.layer.cornerRadius = 22
        dot.layer.borderWidth = 1.5
        dot.layer.borderColor = UIColor(white: 1, alpha: 0.8).cgColor
        dot.isUserInteractionEnabled = false
        dot.alpha = 0
        return dot
    }()

    private func follow(_ g: UIGestureRecognizer) {
        guard ProcessInfo.processInfo.environment["OPENREMOTE_FINGER"] != nil else { return }
        if finger.superview == nil { addSubview(finger) }
        bringSubviewToFront(finger)
        finger.center = g.location(in: self)
        let on = g.state == .began || g.state == .changed
        UIView.animate(withDuration: on ? 0.05 : 0.25) { self.finger.alpha = on ? 1 : 0 }
    }

    private var fitted: CGSize {
        let scale = min(bounds.width / desktop.width, bounds.height / desktop.height)
        return CGSize(width: desktop.width * scale, height: desktop.height * scale)
    }

    private func place() {
        guard bounds.width > 0 else { return }
        let size = CGSize(width: fitted.width * zoom, height: fitted.height * zoom)
        let visible = bounds.height - covered
        var origin = CGPoint(x: (bounds.width - size.width) / 2 + pan.x, y: (max(bounds.height, size.height) - size.height) / 2 + pan.y)
        if size.width > bounds.width { origin.x = min(0, max(bounds.width - size.width, origin.x)) } else { origin.x = (bounds.width - size.width) / 2 }
        if size.height > bounds.height { origin.y = min(0, max(bounds.height - size.height, origin.y)) } else { origin.y = zoom > 1 ? origin.y : 0 }
        if covered > 0 {
            let bottom = caret.map { ($0.maxY) * size.height + 28 } ?? size.height
            origin.y = min(origin.y, max(visible - bottom, visible - size.height))
        }
        let frame = CGRect(origin: origin, size: size)
        if surface.transform == .identity, surface.frame != frame { surface.frame = frame }
    }

    private func unit(_ g: UIGestureRecognizer) -> CGPoint {
        let p = g.location(in: surface)
        return CGPoint(x: min(max(p.x / surface.bounds.width, 0), 1), y: min(max(p.y / surface.bounds.height, 0), 1))
    }

    private func pixels(_ unit: CGPoint) -> CGPoint {
        let s = traitCollection.displayScale
        return CGPoint(x: unit.x * surface.bounds.width * s, y: unit.y * surface.bounds.height * s)
    }

    private var pointsPerTouch: CGFloat {
        desktop.width / max(surface.bounds.width, 1)
    }

    @objc private func tap(_ g: UITapGestureRecognizer) {
        coast = nil
        if trackpad { return press(.left, at: cursor) }
        let at = unit(g)
        let app = Assist.shared.focus.app
        Assist.shared.snap(at, radius: 15 * pointsPerTouch) { [self] point, role in
            press(.left, at: point)
            typed = ["AXTextField", "AXTextArea", "AXSearchField", "AXComboBox"].contains(role)
            if typed { surface.type(true) }
            settle?.cancel()
            settle = Task { [weak self] in
                for _ in 0..<5 {
                    try? await Task.sleep(for: .milliseconds(150))
                    guard !Task.isCancelled, let self else { return }
                    if Assist.shared.focus.app != app { break }
                    if Assist.shared.focus.on {
                        surface.type(true)
                        return
                    }
                }
                if !(self?.typed ?? true) { self?.surface.type(false) }
            }
        }
    }

    @objc private func secondary(_ g: UITapGestureRecognizer) {
        press(.right, at: trackpad ? cursor : unit(g))
    }

    private func press(_ button: Openremote_Wire_V1_ButtonKind, at point: CGPoint) {
        link.send(.pointer(pixels(point)))
        link.send(.button(button, down: true, at: pixels(point)))
        link.send(.button(button, down: false, at: pixels(point)))
        if !trackpad { ripple(at: point, large: button == .right) }
    }

    @objc private func hold(_ g: UILongPressGestureRecognizer) {
        follow(g)
        let at = trackpad ? cursor : unit(g)
        switch g.state {
        case .began:
            coast = nil
            held = at
            dragging = false
            bump.impactOccurred()
            ripple(at: at, large: true)
        case .changed:
            guard let held else { return }
            if !dragging, hypot(at.x - held.x, at.y - held.y) * surface.bounds.width > 8 {
                dragging = true
                link.send(.pointer(pixels(held)))
                link.send(.button(.left, down: true, at: pixels(held)))
            }
            if dragging { link.send(.pointer(pixels(at))) }
        case .ended, .cancelled, .failed:
            if dragging {
                link.send(.button(.left, down: false, at: pixels(at)))
            } else if g.state == .ended, let held {
                press(.right, at: held)
            }
            held = nil
        default: break
        }
    }

    @objc private func slide(_ g: UIPanGestureRecognizer) {
        follow(g)
        let t = g.translation(in: self)
        if g.state == .began {
            lastPan = .zero
            coast = nil
            scrollAt = unit(g)
        }
        let d = CGPoint(x: t.x - lastPan.x, y: t.y - lastPan.y)
        lastPan = t
        if trackpad {
            cursor = CGPoint(x: min(max(cursor.x + d.x / surface.bounds.width, 0), 1), y: min(max(cursor.y + d.y / surface.bounds.height, 0), 1))
            surface.moveCursor(to: CGPoint(x: cursor.x * surface.bounds.width, y: cursor.y * surface.bounds.height))
            link.send(.pointer(pixels(cursor)))
        } else if zoom > 1.01 {
            pan = CGPoint(x: pan.x + d.x, y: pan.y + d.y)
            place()
        } else {
            scroll(d, phase: TouchInput.phase(g.state))
            if g.state == .ended {
                let v = g.velocity(in: self)
                if hypot(v.x, v.y) > 120 { coast = Coast(velocity: v) { [weak self] d, phase in self?.scroll(d, phase: phase) } }
            }
        }
    }

    private func scroll(_ d: CGPoint, phase: Openremote_Wire_V1_ScrollPhase) {
        link.send(.scroll(dx: d.x * pointsPerTouch, dy: d.y * pointsPerTouch, unit: .pixel, phase: phase, at: pixels(scrollAt)))
    }

    @objc private func twoFingers(_ g: UIPanGestureRecognizer) {
        let t = g.translation(in: self)
        if g.state == .began {
            lastPan = .zero
            scrollAt = unit(g)
        }
        let d = CGPoint(x: t.x - lastPan.x, y: t.y - lastPan.y)
        lastPan = t
        if zoom > 1.01 {
            pan = CGPoint(x: pan.x + d.x, y: pan.y + d.y)
            place()
        } else if trackpad {
            scroll(d, phase: TouchInput.phase(g.state))
        }
    }

    @objc private func pinch(_ g: UIPinchGestureRecognizer) {
        if g.state == .began {
            pinchStart = (zoom, unit(g))
            gestureRecognizers?.filter { $0 is UILongPressGestureRecognizer }.forEach {
                $0.isEnabled = false
                $0.isEnabled = true
            }
        }
        guard g.state == .began || g.state == .changed || g.state == .ended else { return }
        let finger = g.location(in: self)
        zoom = min(max(pinchStart.zoom * g.scale, 1), 2.6)
        let size = CGSize(width: fitted.width * zoom, height: fitted.height * zoom)
        pan = CGPoint(
            x: finger.x - pinchStart.unit.x * size.width - (bounds.width - size.width) / 2,
            y: finger.y - pinchStart.unit.y * size.height - (max(bounds.height, size.height) - size.height) / 2
        )
        if g.state == .ended, zoom < 1.15 {
            zoom = 1
            pan = .zero
        }
        UIView.animate(withDuration: g.state == .ended ? 0.2 : 0) { self.place() }
    }

    private func ripple(at unit: CGPoint, large: Bool) {
        let d: CGFloat = large ? 64 : 40
        let dot = UIView(frame: CGRect(x: 0, y: 0, width: d, height: d))
        dot.center = surface.convert(CGPoint(x: unit.x * surface.bounds.width, y: unit.y * surface.bounds.height), to: self)
        dot.backgroundColor = UIColor(white: 0.5, alpha: 0.35)
        dot.layer.borderColor = UIColor(white: 1, alpha: 0.7).cgColor
        dot.layer.borderWidth = 1
        dot.layer.cornerRadius = d / 2
        dot.isUserInteractionEnabled = false
        dot.transform = CGAffineTransform(scaleX: 0.5, y: 0.5)
        addSubview(dot)
        UIView.animate(withDuration: 0.4, delay: 0, options: .curveEaseOut) {
            dot.transform = .identity
            dot.alpha = 0
        } completion: { _ in dot.removeFromSuperview() }
    }
}

@MainActor
final class Coast: NSObject {
    private var velocity: CGPoint
    private var started = false
    private let step: (CGPoint, Openremote_Wire_V1_ScrollPhase) -> Void
    private var timer: CADisplayLink?

    init(velocity: CGPoint, step: @escaping (CGPoint, Openremote_Wire_V1_ScrollPhase) -> Void) {
        self.velocity = velocity
        self.step = step
        super.init()
        let proxy = CoastProxy(self)
        timer = CADisplayLink(target: proxy, selector: #selector(CoastProxy.tick(_:)))
        timer?.add(to: .main, forMode: .common)
    }

    func tick(_ link: CADisplayLink) {
        let dt = link.targetTimestamp - link.timestamp
        let decay = pow(0.998, dt * 1000)
        velocity = CGPoint(x: velocity.x * decay, y: velocity.y * decay)
        if hypot(velocity.x, velocity.y) < 20 {
            step(.zero, .momentumEnded)
            link.invalidate()
        } else {
            step(CGPoint(x: velocity.x * dt, y: velocity.y * dt), started ? .momentumChanged : .momentumBegan)
            started = true
        }
    }
}

@MainActor
private final class CoastProxy: NSObject {
    weak var coast: Coast?

    init(_ coast: Coast) {
        self.coast = coast
    }

    @objc func tick(_ link: CADisplayLink) {
        guard let coast else { return link.invalidate() }
        coast.tick(link)
    }
}
