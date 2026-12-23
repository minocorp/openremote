import AppKit
import SwiftUI
import Testing
@testable import OpenRemote

@MainActor
struct MacSnapshotTests {
    nonisolated static let references = SnapshotReferences(folder: "mac", current: .mac)

    @Test(
        "The Mac references were rendered on this macOS build",
        .enabled(if: MacSnapshotTests.references.checksEnvironment, MacSnapshotTests.references.reason)
    )
    func referencesMatchThisMac() throws {
        try Self.references.requireRecordedEnvironment()
    }

    @Test(
        "Every fixture looks the same on the Mac in both languages and both appearances",
        .enabled(if: MacSnapshotTests.references.compares, MacSnapshotTests.references.reason),
        arguments: SnapshotCase.all { !$0.hasPrefix("pairing-") }
    )
    func fixtureMatchesReference(_ snapshot: SnapshotCase) throws {
        let (store, _) = try Fixtures.store(snapshot.fixture, language: snapshot.language)
        let scene = SnapshotScene(snapshot.fixture, state: store.state)
        let image = try MacRenderer.render(
            MacScene.view(scene, store: store),
            width: MacScene.width(scene),
            height: MacScene.height(scene),
            snapshot: snapshot,
            store: store
        )
        try SnapshotStore.verify(image, in: Self.references, name: snapshot.name)
    }
}

extension SnapshotEnvironment {
    static var mac: SnapshotEnvironment {
        let version = ProcessInfo.processInfo.operatingSystemVersion
        let patch = version.patchVersion > 0 ? ".\(version.patchVersion)" : ""
        let build = ProcessInfo.processInfo.operatingSystemVersionString.firstMatch(of: /\(Build (\w+)\)/)?.1
        return SnapshotEnvironment(
            system: "macOS",
            version: "\(version.majorVersion).\(version.minorVersion)\(patch)",
            build: build.map(String.init) ?? "unknown"
        )
    }
}

@MainActor
enum MacScene {
    @ViewBuilder
    static func view(_ scene: SnapshotScene, store: CoreStore) -> some View {
        switch scene {
        case .home:
            HomeContent(state: store.state)
        case .callout(let callout):
            ProblemView(callout: callout)
        case .session(let session):
            SessionWindowContent(session: session, capsuleShown: true)
        case .files(let session):
            FilesPanel(session: session)
        case .settings:
            SettingsWindow()
        case .onboarding:
            Onboarding()
        case .hostMenu:
            HostMenu()
        case .guide:
            GuideWindow()
        }
    }

    static func width(_ scene: SnapshotScene) -> CGFloat {
        switch scene {
        case .home: 900
        case .session: 960
        case .settings: 560
        case .onboarding: 520
        case .callout, .files: 340
        case .hostMenu: 300
        case .guide: 420
        }
    }

    static func height(_ scene: SnapshotScene) -> CGFloat? {
        switch scene {
        case .home: 600
        case .session: 600
        case .callout, .files, .settings, .onboarding, .hostMenu, .guide: nil
        }
    }
}

final class FixedScaleWindow: NSWindow {
    override var backingScaleFactor: CGFloat {
        SnapshotStore.scale
    }
}

@MainActor
enum MacRenderer {
    static let pinnedPreferences = [
        "AppleLanguages",
        "AppleLocale",
        "AppleAccentColor",
        "AppleFontSmoothing",
        "AppleShowScrollBars",
        "reduceTransparency",
        "reduceMotion",
        "increaseContrast",
        "differentiateWithoutColor",
    ]

    static func render(
        _ view: some View,
        width: CGFloat,
        height: CGFloat?,
        snapshot: SnapshotCase,
        store: CoreStore
    ) throws -> CGImage {
        try SnapshotHost.requireLaunchArguments(pinnedPreferences, scheme: "OpenRemote Mac")
        let root = view
            .frame(width: width, height: height)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(store)
            .environment(\.locale, snapshot.locale)
            .labelLanguage(store.state.language)
            .environment(\.progressDelay, 0)
            .environment(\.displayScale, SnapshotStore.scale)
            .snapshotEnvironment()
        let hosting = NSHostingView(rootView: root)
        let window = FixedScaleWindow(
            contentRect: CGRect(x: 0, y: 0, width: width, height: height ?? width),
            styleMask: [.borderless],
            backing: .buffered,
            defer: true
        )
        window.colorSpace = .sRGB
        window.appearance = NSAppearance(named: snapshot.dark ? .darkAqua : .aqua)
        window.contentView = hosting
        defer { window.contentView = nil }
        let size = CGSize(width: width, height: height ?? hosting.fittingSize.height)
        window.setContentSize(size)
        hosting.frame = CGRect(origin: .zero, size: size)
        hosting.layoutSubtreeIfNeeded()
        let canvas = try canvas(size)
        hosting.displayIgnoringOpacity(hosting.bounds, in: NSGraphicsContext(cgContext: canvas, flipped: false))
        guard let image = canvas.makeImage() else {
            throw SnapshotFailure(description: "Cannot render \(snapshot.name)")
        }
        return image
    }

    private static func canvas(_ size: CGSize) throws -> CGContext {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
            let context = CGContext(
                data: nil,
                width: Int((size.width * SnapshotStore.scale).rounded()),
                height: Int((size.height * SnapshotStore.scale).rounded()),
                bitsPerComponent: 8,
                bytesPerRow: 0,
                space: space,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
        else { throw SnapshotFailure(description: "Cannot allocate a \(size.width)×\(size.height) sRGB canvas") }
        context.scaleBy(x: SnapshotStore.scale, y: SnapshotStore.scale)
        return context
    }
}
