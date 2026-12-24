import AppKit
import ApplicationServices
import Network

let system = AXUIElementCreateSystemWide()
AXUIElementSetMessagingTimeout(system, 0.15)
let pressable: Set<String> = [
    "AXButton", "AXLink", "AXMenuItem", "AXMenuBarItem", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton",
    "AXTextField", "AXSearchField", "AXComboBox", "AXDockItem", "AXDisclosureTriangle", "AXSlider", "AXIncrementor", "AXTab", "AXSwitch",
]
let typable: Set<String> = ["AXTextField", "AXTextArea", "AXSearchField", "AXComboBox"]

func value<T>(_ e: AXUIElement, _ name: String) -> T? {
    var v: CFTypeRef?
    guard AXUIElementCopyAttributeValue(e, name as CFString, &v) == .success else { return nil }
    return v as? T
}
func frame(_ e: AXUIElement) -> CGRect? {
    var p: CFTypeRef?, s: CFTypeRef?
    guard AXUIElementCopyAttributeValue(e, "AXPosition" as CFString, &p) == .success,
        AXUIElementCopyAttributeValue(e, "AXSize" as CFString, &s) == .success else { return nil }
    var o = CGPoint.zero, z = CGSize.zero
    AXValueGetValue(p as! AXValue, .cgPoint, &o)
    AXValueGetValue(s as! AXValue, .cgSize, &z)
    return CGRect(origin: o, size: z)
}
func hit(_ p: CGPoint) -> (String, CGRect)? {
    var e: AXUIElement?
    guard AXUIElementCopyElementAtPosition(system, Float(p.x), Float(p.y), &e) == .success, var cur = e else { return nil }
    for _ in 0..<4 {
        let role: String = value(cur, "AXRole") ?? ""
        if role == "AXTextArea", let f = frame(cur) { return ("AXTextArea", f) }
        if pressable.contains(role), let f = frame(cur), f.width > 0 { return (role, f) }
        guard let up: AnyObject = value(cur, "AXParent") else { return nil }
        cur = up as! AXUIElement
    }
    return nil
}
func snap(_ p: CGPoint, _ r: CGFloat) -> (CGPoint, String, CGRect?) {
    if let (role, f) = hit(p) { return (p, role, f) }
    var best: (CGFloat, CGPoint, String, CGRect)?
    for ring in stride(from: CGFloat(5), through: r, by: 5) {
        for i in 0..<12 {
            let a = CGFloat(i) / 12 * 2 * .pi
            guard let (role, f) = hit(CGPoint(x: p.x + cos(a) * ring, y: p.y + sin(a) * ring)), role != "AXTextArea" else { continue }
            let inner = f.insetBy(dx: min(f.width / 2, 4), dy: min(f.height / 2, 4))
            let q = CGPoint(x: min(max(p.x, inner.minX), inner.maxX), y: min(max(p.y, inner.minY), inner.maxY))
            let d = hypot(q.x - p.x, q.y - p.y)
            if d < best?.0 ?? .infinity { best = (d, q, role, f) }
        }
        if best != nil { break }
    }
    return best.map { ($0.1, $0.2, $0.3) } ?? (p, "", nil)
}
nonisolated(unsafe) var opened: Set<pid_t> = []
func focus() -> (Bool, CGRect?) {
    guard let app = NSWorkspace.shared.frontmostApplication else { return (false, nil) }
    let ax = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 0.15)
    if opened.insert(app.processIdentifier).inserted {
        print("manual", app.bundleIdentifier ?? "", AXUIElementSetAttributeValue(ax, "AXManualAccessibility" as CFString, kCFBooleanTrue).rawValue); fflush(stdout)
    }
    guard let e: AnyObject = value(ax, "AXFocusedUIElement") else { return (false, nil) }
    let el = e as! AXUIElement
    let role: String = value(el, "AXRole") ?? ""
    guard typable.contains(role) else { return (false, nil) }
    var range: CFTypeRef?, bounds: CFTypeRef?
    if AXUIElementCopyAttributeValue(el, "AXSelectedTextRange" as CFString, &range) == .success, let range,
        AXUIElementCopyParameterizedAttributeValue(el, "AXBoundsForRange" as CFString, range, &bounds) == .success, let bounds
    {
        var r = CGRect.zero
        AXValueGetValue(bounds as! AXValue, .cgRect, &r)
        if r.height > 0, r.height < 200 { return (true, r) }
    }
    let f = frame(el)
    return (true, f.map { $0.height > 80 ? CGRect(x: $0.minX, y: $0.minY, width: 2, height: 20) : $0 })
}
let widths = (CGDisplayCopyAllDisplayModes(CGMainDisplayID(), [kCGDisplayShowDuplicateLowResolutionModes: true] as CFDictionary) as! [CGDisplayMode])
    .filter { $0.pixelWidth == $0.width * 2 && $0.height * 10 > $0.width * 17 && $0.width >= 512 }.sorted { $0.width < $1.width }
var needs: [String: CGFloat] = [:]
var base: CGFloat = 640
func shape(_ width: CGFloat) {
    guard let mode = widths.first(where: { CGFloat($0.width) >= width - 1 }) ?? widths.last, mode.width != Int(bounds().width) else { return }
    var c: CGDisplayConfigRef?
    CGBeginDisplayConfiguration(&c)
    CGConfigureDisplayWithDisplayMode(c, CGMainDisplayID(), mode, nil)
    CGCompleteDisplayConfiguration(c, .permanently)
    print("shape", mode.width, mode.height); fflush(stdout)
}
func fill() {
    guard let app = NSWorkspace.shared.frontmostApplication, app.bundleIdentifier != "com.apple.finder" || true,
        let screen = NSScreen.main else { return }
    let ax = AXUIElementCreateApplication(app.processIdentifier)
    guard let w: AnyObject = value(ax, "AXFocusedWindow") else { return }
    let win = w as! AXUIElement
    guard (value(win, "AXSubrole") as String?) == "AXStandardWindow", let now = frame(win) else { return }
    let who = app.bundleIdentifier ?? ""
    let need = max(needs[who] ?? 0, base)
    if widths.first(where: { CGFloat($0.width) >= need - 1 })?.width != Int(bounds().width) { return shape(need) }
    let v = screen.visibleFrame, h = screen.frame.height
    let want = CGRect(x: v.minX, y: h - v.maxY, width: v.width, height: v.height)
    if abs(now.width - want.width) < 6, abs(now.height - want.height) < 6 { return }
    var settable = DarwinBoolean(false)
    AXUIElementIsAttributeSettable(win, "AXSize" as CFString, &settable)
    guard settable.boolValue else { return }
    var o = want.origin, z = want.size
    AXUIElementSetAttributeValue(win, "AXPosition" as CFString, AXValueCreate(.cgPoint, &o)!)
    AXUIElementSetAttributeValue(win, "AXSize" as CFString, AXValueCreate(.cgSize, &z)!)
    AXUIElementSetAttributeValue(win, "AXPosition" as CFString, AXValueCreate(.cgPoint, &o)!)
    if let got = frame(win), got.width > want.width + 2 { needs[who] = got.width; print("needs", who, got.width); fflush(stdout) }
}

let fills = CommandLine.arguments.contains("fill")
var clients: [NWConnection] = []
var last = ""
func bounds() -> CGRect { CGDisplayBounds(CGMainDisplayID()) }
func send(_ o: [String: Any], to c: NWConnection) {
    var d = try! JSONSerialization.data(withJSONObject: o); d.append(10)
    c.send(content: d, completion: .contentProcessed { _ in })
}
func focusMessage() -> [String: Any] {
    let (on, r) = focus(); let b = bounds()
    var o: [String: Any] = ["op": "focus", "on": on, "w": b.width, "h": b.height, "app": Int(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0)]
    if let r { o["x"] = r.minX / b.width; o["y"] = r.minY / b.height; o["ch"] = r.height / b.height }
    return o
}
func handle(_ line: Data, _ c: NWConnection) {
    guard let o = try? JSONSerialization.jsonObject(with: line) as? [String: Any], let op = o["op"] as? String else { return }
    let b = bounds()
    switch op {
    case "snap":
        let p = CGPoint(x: (o["x"] as! Double) * b.width, y: (o["y"] as! Double) * b.height)
        let t = Date()
        let (q, role, f) = snap(p, CGFloat(o["r"] as! Double))
        print("snap", p, "->", q, role, f ?? .zero, Int(Date().timeIntervalSince(t) * 1000), "ms"); fflush(stdout)
        send(["op": "snap", "id": o["id"]!, "x": q.x / b.width, "y": q.y / b.height, "role": role], to: c)
    case "overview":
        let p = Process(); p.executableURL = URL(filePath: "/usr/bin/open"); p.arguments = ["-a", "Mission Control"]; try? p.run()
    case "base": base = CGFloat(o["w"] as! Int)
    default: break
    }
}
func read(_ c: NWConnection, _ rest: Data = Data()) {
    c.receive(minimumIncompleteLength: 1, maximumLength: 65536) { d, _, done, err in
        var buf = rest; if let d { buf.append(d) }
        while let i = buf.firstIndex(of: 10) { handle(buf[buf.startIndex..<i], c); buf = Data(buf[(i + 1)...]) }
        if done || err != nil { clients.removeAll { $0 === c } } else { read(c, buf) }
    }
}
let listener = try NWListener(using: .tcp, on: 41999)
listener.newConnectionHandler = { c in clients.append(c); c.start(queue: .main); read(c); last = "" }
listener.start(queue: .main)
Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { _ in
    if fills { fill() }
    guard !clients.isEmpty else { return }
    let m = focusMessage(); let s = String(describing: m.sorted { $0.key < $1.key })
    if s != last { last = s; clients.forEach { send(m, to: $0) } }
}
print("trusted", AXIsProcessTrusted()); fflush(stdout)
RunLoop.main.run()
