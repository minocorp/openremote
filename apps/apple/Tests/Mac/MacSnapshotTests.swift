import AppKit
import SwiftUI
import Testing
@testable import OpenRemote

@MainActor
struct MacSnapshotTests {
    @Test("Every fixture looks the same on the Mac in both languages and both appearances", arguments: SnapshotCase.all { !$0.hasPrefix("pairing-") })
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
        try SnapshotStore.verify(image, folder: "mac", name: snapshot.name)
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
        }
    }

    static func height(_ scene: SnapshotScene) -> CGFloat? {
        switch scene {
        case .home: 600
        case .session: 600
        case .callout, .files, .settings, .onboarding, .hostMenu: nil
        }
    }
}

@MainActor
enum MacRenderer {
    static func render(
        _ view: some View,
        width: CGFloat,
        height: CGFloat?,
        snapshot: SnapshotCase,
        store: CoreStore
    ) throws -> CGImage {
        let root = view
            .frame(width: width, height: height)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(store)
            .environment(\.locale, snapshot.locale)
            .labelLanguage(store.state.language)
            .environment(\.progressDelay, 0)
            .transaction { $0.disablesAnimations = true }
        let hosting = NSHostingView(rootView: root)
        let fitting = hosting.fittingSize
        let size = CGSize(width: width, height: height ?? fitting.height)
        let window = NSWindow(
            contentRect: CGRect(origin: .zero, size: size),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: snapshot.dark ? .darkAqua : .aqua)
        window.contentView = hosting
        hosting.frame = CGRect(origin: .zero, size: size)
        hosting.layoutSubtreeIfNeeded()
        guard
            let bitmap = NSBitmapImageRep(
                bitmapDataPlanes: nil,
                pixelsWide: Int(size.width),
                pixelsHigh: Int(size.height),
                bitsPerSample: 8,
                samplesPerPixel: 4,
                hasAlpha: true,
                isPlanar: false,
                colorSpaceName: .deviceRGB,
                bytesPerRow: 0,
                bitsPerPixel: 0
            )
        else { throw SnapshotFailure(description: "Cannot allocate a bitmap for \(snapshot.name)") }
        bitmap.size = size
        hosting.cacheDisplay(in: hosting.bounds, to: bitmap)
        window.contentView = nil
        guard let image = bitmap.cgImage else {
            throw SnapshotFailure(description: "Cannot render \(snapshot.name)")
        }
        return image
    }
}
