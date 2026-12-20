import SwiftUI
import Testing
import UIKit
@testable import OpenRemote

@MainActor
struct PhoneSnapshotTests {
    nonisolated static let cases = SnapshotCase.all { name in
        !name.hasPrefix("onboarding-") && !name.hasPrefix("host-") && (!name.hasPrefix("settings-") || name == "settings-host-ready")
    }

    @Test("Every viewer fixture looks the same on this device in both languages and both appearances", arguments: cases)
    func fixtureMatchesReference(_ snapshot: SnapshotCase) throws {
        let (store, _) = try Fixtures.store(snapshot.fixture, language: snapshot.language)
        let scene = SnapshotScene(snapshot.fixture, state: store.state)
        let image = try PhoneRenderer.render(PhoneScene.view(scene, store: store), fitted: PhoneScene.fitted(scene), snapshot: snapshot, store: store)
        let folder = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        try SnapshotStore.verify(image, folder: folder, name: snapshot.name)
    }
}

@MainActor
enum PhoneScene {
    @ViewBuilder
    static func view(_ scene: SnapshotScene, store: CoreStore) -> some View {
        switch scene {
        case .home, .onboarding, .hostMenu:
            NavigationStack { HomeView() }
        case .callout(let callout):
            ProblemView(callout: callout)
        case .session(let session):
            SessionView(id: session.id, capsuleShown: true)
        case .files(let session):
            FilesPanel(session: session)
        case .settings:
            NavigationStack { PhoneSettings() }
        }
    }

    static func fitted(_ scene: SnapshotScene) -> Bool {
        switch scene {
        case .callout, .files: true
        case .home, .session, .settings, .onboarding, .hostMenu: false
        }
    }
}

@MainActor
enum PhoneRenderer {
    static func render(_ view: some View, fitted: Bool, snapshot: SnapshotCase, store: CoreStore) throws -> CGImage {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
            throw SnapshotFailure(description: "No window scene to render \(snapshot.name)")
        }
        let root = view
            .background(Color(uiColor: .systemBackground))
            .environment(store)
            .environment(\.locale, snapshot.locale)
            .labelLanguage(store.state.language)
            .environment(\.progressDelay, 0)
            .transaction { $0.disablesAnimations = true }
        let controller = UIHostingController(rootView: root)
        if fitted {
            controller.safeAreaRegions = []
        }
        controller.traitOverrides.preferredContentSizeCategory = .large
        controller.traitOverrides.userInterfaceStyle = snapshot.dark ? .dark : .light
        let screen = scene.screen.bounds.size
        let size = fitted ? controller.sizeThatFits(in: CGSize(width: screen.width, height: .infinity)) : screen
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: CGSize(width: screen.width, height: size.height))
        window.overrideUserInterfaceStyle = snapshot.dark ? .dark : .light
        window.rootViewController = controller
        window.isHidden = false
        controller.view.frame = window.bounds
        controller.view.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        window.isHidden = true
        window.rootViewController = nil
        guard let cgImage = image.cgImage else {
            throw SnapshotFailure(description: "Cannot render \(snapshot.name)")
        }
        return cgImage
    }
}
