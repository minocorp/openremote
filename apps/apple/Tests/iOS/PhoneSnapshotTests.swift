import SwiftUI
import Testing
import UIKit
@testable import OpenRemote

@MainActor
struct PhoneSnapshotTests {
    nonisolated static let references = SnapshotReferences(
        folder: SnapshotEnvironment.simulator.device?.hasPrefix("iPad") == true ? "ipad" : "iphone",
        current: .simulator
    )

    nonisolated static let cases = SnapshotCase.all { name in
        !name.hasPrefix("onboarding-") && !name.hasPrefix("host-") && (!name.hasPrefix("settings-") || name == "settings-host-ready")
    }

    @Test(
        "The references for this simulator were rendered on the same runtime and device",
        .enabled(if: PhoneSnapshotTests.references.checksEnvironment, PhoneSnapshotTests.references.reason)
    )
    func referencesMatchThisSimulator() throws {
        try Self.references.requireRecordedEnvironment()
    }

    @Test(
        "Every viewer fixture looks the same on this device in both languages and both appearances",
        .enabled(if: PhoneSnapshotTests.references.compares, PhoneSnapshotTests.references.reason),
        arguments: cases
    )
    func fixtureMatchesReference(_ snapshot: SnapshotCase) throws {
        let (store, _) = try Fixtures.store(snapshot.fixture, language: snapshot.language)
        let scene = SnapshotScene(snapshot.fixture, state: store.state)
        let image = try PhoneRenderer.render(PhoneScene.view(scene, store: store), fitted: PhoneScene.fitted(scene), snapshot: snapshot, store: store)
        try SnapshotStore.verify(image, in: Self.references, name: snapshot.name)
    }
}

extension SnapshotEnvironment {
    static var simulator: SnapshotEnvironment {
        let environment = ProcessInfo.processInfo.environment
        let deviceType = environment["SIMULATOR_CAPABILITIES"].flatMap { path in
            URL(filePath: path).pathComponents.first { $0.hasSuffix(".simdevicetype") }
        }
        return SnapshotEnvironment(
            system: "iOS Simulator",
            version: environment["SIMULATOR_RUNTIME_VERSION"] ?? "unknown",
            build: environment["SIMULATOR_RUNTIME_BUILD_VERSION"] ?? "unknown",
            device: deviceType.map { String($0.dropLast(".simdevicetype".count)) } ?? "unknown"
        )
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
        case .guide(let guide):
            GuideView(guide: guide).padding(Tokens.Space.xl)
        }
    }

    static func fitted(_ scene: SnapshotScene) -> Bool {
        switch scene {
        case .callout, .files, .guide: true
        case .home, .session, .settings, .onboarding, .hostMenu: false
        }
    }
}

@MainActor
enum PhoneRenderer {
    static let pinnedPreferences = ["AppleLanguages", "AppleLocale"]

    static func render(_ view: some View, fitted: Bool, snapshot: SnapshotCase, store: CoreStore) throws -> CGImage {
        try SnapshotHost.requireLaunchArguments(pinnedPreferences, scheme: "OpenRemote iOS")
        try requireDefaultAccessibility()
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
            throw SnapshotFailure(description: "No window scene to render \(snapshot.name)")
        }
        let root = view
            .background(Color(uiColor: .systemBackground))
            .environment(store)
            .environment(\.locale, snapshot.locale)
            .labelLanguage(store.state.language)
            .environment(\.progressDelay, 0)
            .snapshotEnvironment()
        let controller = UIHostingController(rootView: root)
        if fitted {
            controller.safeAreaRegions = []
        }
        controller.traitOverrides.preferredContentSizeCategory = .large
        controller.traitOverrides.userInterfaceStyle = snapshot.dark ? .dark : .light
        controller.traitOverrides.legibilityWeight = .regular
        controller.traitOverrides.accessibilityContrast = .normal
        let screen = scene.screen.bounds.size
        let size = fitted ? controller.sizeThatFits(in: CGSize(width: screen.width, height: .infinity)) : screen
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: CGSize(width: screen.width, height: size.height))
        window.overrideUserInterfaceStyle = snapshot.dark ? .dark : .light
        window.layer.speed = 0
        window.rootViewController = controller
        window.isHidden = false
        controller.view.frame = window.bounds
        controller.view.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.scale = SnapshotStore.scale
        format.preferredRange = .standard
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

    private static func requireDefaultAccessibility() throws {
        let changed = [
            ("Reduce Transparency", UIAccessibility.isReduceTransparencyEnabled),
            ("Reduce Motion", UIAccessibility.isReduceMotionEnabled),
            ("Button Shapes", UIAccessibility.buttonShapesEnabled),
            ("On/Off Labels", UIAccessibility.isOnOffSwitchLabelsEnabled),
            ("Differentiate Without Color", UIAccessibility.shouldDifferentiateWithoutColor),
            ("Smart Invert", UIAccessibility.isInvertColorsEnabled),
            ("Grayscale", UIAccessibility.isGrayscaleEnabled),
        ].filter(\.1).map(\.0)
        guard changed.isEmpty else {
            throw SnapshotFailure(
                description:
                    "This simulator has \(changed.joined(separator: ", ")) turned on. The references use the accessibility defaults; reset the simulator's settings"
            )
        }
    }
}
