import Foundation
import Testing
@testable import OpenRemote

struct ShellSourceTests {
    static let root = URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()

    static func sources() -> [(name: String, text: String)] {
        ["Shared/Sources", "Mac", "iOS"].flatMap { folder in
            let files = FileManager.default.enumerator(at: root.appending(path: folder), includingPropertiesForKeys: nil)?
                .allObjects
                .compactMap { $0 as? URL }
                .filter { $0.pathExtension == "swift" && !$0.path(percentEncoded: false).contains("/generated/") } ?? []
            return files.compactMap { url in
                (try? String(contentsOf: url, encoding: .utf8)).map { (name: url.lastPathComponent, text: $0) }
            }
        }
    }

    @Test("The shell sources are found")
    func shellSourcesAreFound() {
        #expect(Self.sources().count > 30)
    }

    @Test("No shell source picks words from the kind of problem or chooses Korean particles")
    func noShellSourcePicksWords() {
        let forbidden = ["OneOf_Problem", "problem.problem", "이/가", "을/를", "은/는", "과/와", "으로/로", "particle", "Phrase"]
        for source in Self.sources() {
            for word in forbidden {
                #expect(!source.text.contains(word), "\(source.name) mentions \(word)")
            }
        }
    }

    @Test("No shell source reads a value that only feeds the words")
    func noShellSourceReadsWordingInputs() {
        let inputs = ["incomingFiles", "byDevice", "lastSeenUnixS", "rttMs", "hasStats", "hasBusy", "hasHint", "OneOf_Cause", "cause.cause", "OneOf_Status"]
        for source in Self.sources() {
            for word in inputs {
                #expect(!source.text.contains(word), "\(source.name) reads \(word)")
            }
        }
    }

    @Test("No shell source looks among the sessions for what a card should say")
    func noShellSourceLooksUpEndings() {
        for source in Self.sources() {
            #expect(!source.text.contains("phase.ended"), "\(source.name) reads an ending off a session")
        }
    }

    @Test("No shell source chooses how a session closes, whether it gets a window or what a notice offers")
    func noShellSourceDecidesSessionsOrNotices() {
        let decisions = [
            "cancelConnect", ".disconnect(", "$0.disconnect", "isEnded", ".approvalRequested", ".machineOnline", ".transferDone",
            "session.fullKeyboard &&", "phase == .streaming",
        ]
        for source in Self.sources() {
            for word in decisions {
                #expect(!source.text.contains(word), "\(source.name) decides with \(word)")
            }
        }
    }

    @Test("No shell source works out the home layout or whether a device is connected from other fields")
    func noShellSourceDecidesHomeOrIndicator() {
        let decisions = ["state.hasProblem", "machines.isEmpty", "hasCurrent"]
        for source in Self.sources() {
            for word in decisions {
                #expect(!source.text.contains(word), "\(source.name) decides with \(word)")
            }
        }
    }

    @Test("Every fixed label the shell looks up exists in both languages and takes nothing from the state")
    func fixedLabelsExistInBothLanguages() {
        let keys = Set(Self.sources().flatMap { source in source.text.matches(of: /labels\("([a-z0-9_.]+)"\)/).map { String($0.1) } })
        #expect(keys.count > 30)
        for language in Fixtures.languages {
            let labels = Labels(language: language)
            for key in keys {
                #expect(labels(key) != key, "\(key) has no \(language) words")
                #expect(!labels(key).contains("{"), "\(key) takes a value from the state")
            }
        }
    }
}
