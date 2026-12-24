import Foundation
import Network

struct RemoteFocus: Equatable {
    var on = false
    var caret: CGRect?
    var app = 0
}

@MainActor
@Observable
final class Assist {
    static let shared = Assist()
    var focus = RemoteFocus()
    var desktop = CGSize(width: 640, height: 1136)
    @ObservationIgnored private var connection: NWConnection?
    @ObservationIgnored private var waiting: [Int: (CGPoint, String) -> Void] = [:]
    @ObservationIgnored private var next = 0
    @ObservationIgnored private var rest = Data()

    func start() {
        guard connection == nil, let at = ProcessInfo.processInfo.environment["OPENREMOTE_ASSIST"] else { return }
        let c = NWConnection(host: NWEndpoint.Host(at), port: 41999, using: .tcp)
        connection = c
        c.start(queue: .main)
        receive(c)
        let saved = UserDefaults.standard.integer(forKey: "size")
        base(saved == 0 ? 640 : saved)
    }

    func stop() {
        connection?.cancel()
        connection = nil
        focus = RemoteFocus()
    }

    func snap(_ unit: CGPoint, radius: CGFloat, then: @escaping (CGPoint, String) -> Void) {
        guard connection?.state == .ready else { return then(unit, "") }
        next += 1
        let id = next
        waiting[id] = then
        send(["op": "snap", "id": id, "x": unit.x, "y": unit.y, "r": radius])
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            self?.waiting.removeValue(forKey: id)?(unit, "")
        }
    }

    func overview() {
        send(["op": "overview"])
    }

    func base(_ width: Int) {
        send(["op": "base", "w": width])
    }

    private func send(_ object: [String: Any]) {
        guard var data = try? JSONSerialization.data(withJSONObject: object) else { return }
        data.append(10)
        connection?.send(content: data, completion: .contentProcessed { _ in })
    }

    private func receive(_ c: NWConnection) {
        c.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, done, error in
            MainActor.assumeIsolated {
                if let data { self.rest.append(data) }
                while let end = self.rest.firstIndex(of: 10) {
                    self.handle(self.rest[self.rest.startIndex..<end])
                    self.rest = Data(self.rest[(end + 1)...])
                }
                if !done, error == nil { self.receive(c) }
            }
        }
    }

    private func handle(_ line: Data) {
        guard let o = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { return }
        if o["op"] as? String == "snap", let id = o["id"] as? Int, let x = o["x"] as? Double, let y = o["y"] as? Double {
            waiting.removeValue(forKey: id)?(CGPoint(x: x, y: y), o["role"] as? String ?? "")
        } else if o["op"] as? String == "focus" {
            var f = RemoteFocus(on: o["on"] as? Bool ?? false)
            if let x = o["x"] as? Double, let y = o["y"] as? Double {
                f.caret = CGRect(x: x, y: y, width: 0, height: o["ch"] as? Double ?? 0.02)
            }
            f.app = o["app"] as? Int ?? 0
            if let w = o["w"] as? Double, let h = o["h"] as? Double { desktop = CGSize(width: w, height: h) }
            focus = f
        }
    }
}
