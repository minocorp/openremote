import CoreGraphics
import Foundation
import ImageIO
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

    init(_ fixture: String, state: AppState) {
        let callout =
            state.machines.lazy.compactMap { CardCallout($0, explaining: true)?.callout }.first
            ?? state.hiddenMachines.first.map(Callout.init)
        let live = state.sessions.first
        if fixture.hasPrefix("settings-") {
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

enum SnapshotStore {
    static let root = URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .appending(path: "Snapshots")

    private static let channelTolerance = 24
    private static let pixelTolerance = 0.002

    static func verify(_ image: CGImage, folder: String, name: String) throws {
        let url = root.appending(path: folder).appending(path: "\(name).png")
        let recording = ProcessInfo.processInfo.environment["SNAPSHOT_RECORD"] == "1"
        guard !recording, FileManager.default.fileExists(atPath: url.path(percentEncoded: false)) else {
            try write(image, to: url)
            if recording {
                return
            }
            throw SnapshotFailure(description: "Recorded a new reference at \(url.path(percentEncoded: false))")
        }
        let reference = try read(url)
        let mismatch = difference(reference, image)
        guard mismatch <= pixelTolerance else {
            let actual = FileManager.default.temporaryDirectory.appending(path: "\(folder)-\(name).png")
            try write(image, to: actual)
            throw SnapshotFailure(
                description: "\(name) differs from its reference by \(mismatch); actual image at \(actual.path(percentEncoded: false))"
            )
        }
    }

    static func difference(_ lhs: CGImage, _ rhs: CGImage) -> Double {
        guard lhs.width == rhs.width, lhs.height == rhs.height, let left = pixels(lhs), let right = pixels(rhs) else {
            return 1
        }
        var differing = 0
        for pixel in stride(from: 0, to: left.count, by: 4) {
            var largest = 0
            for channel in pixel..<pixel + 4 {
                largest = max(largest, abs(Int(left[channel]) - Int(right[channel])))
            }
            differing += largest > channelTolerance ? 1 : 0
        }
        return Double(differing) / Double(lhs.width * lhs.height)
    }

    private static func pixels(_ image: CGImage) -> [UInt8]? {
        let width = image.width
        let height = image.height
        var buffer = [UInt8](repeating: 0, count: width * height * 4)
        let drawn = buffer.withUnsafeMutableBytes { bytes -> Bool in
            guard let space = CGColorSpace(name: CGColorSpace.sRGB),
                let context = CGContext(
                    data: bytes.baseAddress,
                    width: width,
                    height: height,
                    bitsPerComponent: 8,
                    bytesPerRow: width * 4,
                    space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                )
            else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        return drawn ? buffer : nil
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
