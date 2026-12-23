import CoreGraphics
import Foundation
import ImageIO
import SwiftUI
import Testing
import UniformTypeIdentifiers
@testable import OpenRemote

struct SnapshotCase: Sendable, CustomTestStringConvertible {
    let fixture: String
    let language: String
    let dark: Bool

    var name: String {
        "\(fixture)-\(language)-\(dark ? "dark" : "light")"
    }

    var testDescription: String {
        name
    }

    var locale: Locale {
        Locale(identifier: language)
    }

    static func all(_ include: (String) -> Bool = { _ in true }) -> [SnapshotCase] {
        Fixtures.names.filter(include).flatMap { fixture in
            Fixtures.languages.flatMap { language in
                [false, true].map { SnapshotCase(fixture: fixture, language: language, dark: $0) }
            }
        }
    }
}

enum SnapshotScene {
    case home
    case callout(Callout)
    case session(Session)
    case files(Session)
    case settings
    case onboarding
    case hostMenu
    case guide(Guide)

    init(_ fixture: String, state: AppState) {
        let callout =
            state.machines.lazy.compactMap { CardCallout($0, explaining: true)?.callout }.first
            ?? state.hiddenMachines.first.map(Callout.init)
        let live = state.sessions.first
        if state.hasGuide {
            self = .guide(state.guide)
        } else if fixture.hasPrefix("settings-") {
            self = .settings
        } else if fixture.hasPrefix("onboarding-") {
            self = .onboarding
        } else if fixture.hasPrefix("host-") {
            self = .hostMenu
        } else if fixture == "session-files", let live {
            self = .files(live)
        } else if !fixture.hasPrefix("home-"), let callout {
            self = .callout(callout)
        } else if let live {
            self = .session(live)
        } else {
            self = .home
        }
    }
}

struct SnapshotFailure: Error, CustomStringConvertible {
    let description: String
}

extension View {
    func snapshotEnvironment() -> some View {
        environment(\._accessibilityReduceTransparency, false)
            .environment(\._accessibilityReduceMotion, false)
            .environment(\._accessibilityDifferentiateWithoutColor, false)
            .environment(\._accessibilityInvertColors, false)
            .environment(\._colorSchemeContrast, .standard)
            .environment(\.legibilityWeight, .regular)
            .environment(\.appVersion, "0.1.0")
            .transaction { $0.disablesAnimations = true }
    }
}

enum SnapshotHost {
    static func requireLaunchArguments(_ keys: [String], scheme: String) throws {
        let launched = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
        let missing = keys.filter { launched[$0] == nil }
        guard missing.isEmpty else {
            throw SnapshotFailure(
                description:
                    "The test host was launched without \(missing.map { "-\($0)" }.joined(separator: ", ")). The \(scheme) scheme passes them so that this machine's own settings do not change the pixels"
            )
        }
    }
}

enum SnapshotStore {
    static let scale: CGFloat = 2

    static let root = URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .appending(path: "Snapshots")

    static var recording: Bool {
        ProcessInfo.processInfo.environment["SNAPSHOT_RECORD"] == "1"
    }

    static func verify(_ image: CGImage, in references: SnapshotReferences, name: String) throws {
        let url = references.url.appending(path: "\(name).png")
        let actual = try SnapshotPixels(image)
        guard !recording, FileManager.default.fileExists(atPath: url.path(percentEncoded: false)) else {
            try write(actual.image(), to: url)
            if recording {
                try references.recordEnvironment()
                return
            }
            Attachment.record(try actual.image(), named: "\(name)-actual", as: .png)
            throw SnapshotFailure(description: "Recorded a new reference at \(url.path(percentEncoded: false))")
        }
        let reference = try SnapshotPixels(read(url))
        guard reference.width == actual.width, reference.height == actual.height else {
            Attachment.record(try actual.image(), named: "\(name)-actual", as: .png)
            Attachment.record(try reference.image(), named: "\(name)-reference", as: .png)
            throw SnapshotFailure(
                description:
                    "\(name) is \(actual.width)×\(actual.height) pixels but its reference is \(reference.width)×\(reference.height)"
            )
        }
        let difference = PerceptualDifference(reference: reference, actual: actual)
        guard difference.isVisible else {
            return
        }
        Attachment.record(try actual.image(), named: "\(name)-actual", as: .png)
        Attachment.record(try reference.image(), named: "\(name)-reference", as: .png)
        Attachment.record(try difference.picture(over: reference).image(), named: "\(name)-difference", as: .png)
        throw SnapshotFailure(description: "\(name) differs visibly from its reference: \(difference)")
    }

    private static func read(_ url: URL) throws -> CGImage {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { throw SnapshotFailure(description: "Unreadable reference \(url.path(percentEncoded: false))") }
        return image
    }

    private static func write(_ image: CGImage, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw SnapshotFailure(description: "Cannot write \(url.path(percentEncoded: false))") }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else {
            throw SnapshotFailure(description: "Cannot finish \(url.path(percentEncoded: false))")
        }
    }
}
