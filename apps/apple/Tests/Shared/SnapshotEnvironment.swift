import Foundation
import Testing

struct SnapshotEnvironment: Codable, Equatable, Sendable, CustomStringConvertible {
    let system: String
    let version: String
    let build: String
    var device: String?

    var description: String {
        "\(system) \(version) (\(build))" + (device.map { " on \($0)" } ?? "")
    }
}

struct SnapshotReferences: Sendable {
    static let recordedEnvironmentFile = "environment.json"

    let folder: String
    let current: SnapshotEnvironment
    let recorded: SnapshotEnvironment?

    init(folder: String, current: SnapshotEnvironment) {
        self.folder = folder
        self.current = current
        recorded = try? JSONDecoder().decode(SnapshotEnvironment.self, from: Data(contentsOf: Self.environmentURL(folder)))
    }

    var compares: Bool {
        SnapshotStore.recording || recorded == current
    }

    var checksEnvironment: Bool {
        compares || Self.environmentRequired
    }

    var reason: Comment {
        Comment(rawValue: compares ? "The \(folder) references were rendered on \(current), like this run" : mismatch)
    }

    var url: URL {
        SnapshotStore.root.appending(path: folder)
    }

    func requireRecordedEnvironment() throws {
        guard compares else {
            throw SnapshotFailure(
                description:
                    "\(mismatch) Record them on this environment: add the record-snapshots label to the pull request or run the snapshots workflow, then replace apps/apple/Tests/Snapshots/\(folder) with its snapshots artifact. On a machine that matches, run xcodebuild test with TEST_RUNNER_SNAPSHOT_RECORD=1"
            )
        }
    }

    func recordEnvironment() throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        var data = try encoder.encode(current)
        data.append(contentsOf: Array("\n".utf8))
        try data.write(to: Self.environmentURL(folder), options: .atomic)
    }

    private var mismatch: String {
        let recorded = recorded.map { "were rendered on \($0)" } ?? "have no \(Self.recordedEnvironmentFile)"
        let rule = "Snapshots compare only on the environment they were rendered in, because control metrics change between OS builds."
        return "The \(folder) references \(recorded), but this run is on \(current). \(rule)"
    }

    private static var environmentRequired: Bool {
        ProcessInfo.processInfo.environment["SNAPSHOT_ENVIRONMENT"] == "required"
    }

    private static func environmentURL(_ folder: String) -> URL {
        SnapshotStore.root.appending(path: folder).appending(path: recordedEnvironmentFile)
    }
}
