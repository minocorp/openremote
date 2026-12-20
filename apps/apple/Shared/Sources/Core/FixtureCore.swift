import Foundation
import QuartzCore

@MainActor
final class FixtureCore: CoreChannel {
    struct SentInput: Equatable {
        let session: UInt64
        let input: Input
    }

    nonisolated static let directory = URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .appending(path: "design/states/generated")

    private(set) var sent: [Intent] = []
    private(set) var inputs: [SentInput] = []
    private(set) var surfaces: [UInt64: SurfaceSize] = [:]
    private var messages: [FromCore]

    init(messages: [FromCore]) {
        self.messages = messages
    }

    convenience init(state: AppState) {
        self.init(messages: [.with { $0.state = state }])
    }

    convenience init(named name: String, language: String) throws {
        try self.init(state: Self.load(name, language: language))
    }

    nonisolated static func names(in language: String) throws -> [String] {
        try FileManager.default.contentsOfDirectory(at: directory.appending(path: language), includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "json" }
            .map { $0.deletingPathExtension().lastPathComponent }
            .sorted()
    }

    nonisolated static func load(_ name: String, language: String) throws -> AppState {
        let folder = directory.appending(path: language)
        let text = try String(contentsOf: folder.appending(path: "\(name).json"), encoding: .utf8)
        var state = try AppState(jsonString: text)
        state.machines = state.machines.map { machine in
            var machine = machine
            machine.thumbnailPath = locating(machine.thumbnailPath, from: folder)
            return machine
        }
        state.sessions = state.sessions.map { session in
            var session = session
            session.thumbnailPath = locating(session.thumbnailPath, from: folder)
            return session
        }
        return state
    }

    private nonisolated static func locating(_ path: String, from folder: URL) -> String {
        path.isEmpty ? path : folder.appending(path: path).standardized.path(percentEncoded: false)
    }

    func start(receiving receive: @escaping @MainActor (FromCore) -> Void) {
        let pending = messages
        messages = []
        pending.forEach(receive)
    }

    func send(_ intent: Intent) {
        sent.append(intent)
    }

    func send(_ input: Input, to session: UInt64) {
        inputs.append(SentInput(session: session, input: input))
    }

    func attachSurface(_ layer: CAMetalLayer, to session: UInt64, size: SurfaceSize) -> Bool {
        surfaces[session] = size
        return true
    }

    func resizeSurface(of session: UInt64, to size: SurfaceSize) {
        surfaces[session] = size
    }

    func detachSurface(of session: UInt64) {
        surfaces[session] = nil
    }
}
