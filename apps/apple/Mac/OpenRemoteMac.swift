import AppKit
import SwiftUI

enum SceneID {
    static let home = "home"
    static let session = "session"
    static let onboarding = "onboarding"
    static let guide = "guide"
}

@main
struct OpenRemoteMac: App {
    @NSApplicationDelegateAdaptor(LaunchDelegate.self) private var launch
    @State private var store: CoreStore

    init() {
        let store = CoreFactory.makeStore()
        store.onOpenURL = { link in
            guard let url = URL(string: link) else { return }
            NSWorkspace.shared.open(url)
        }
        store.onNotice = NoticePoster(store: store).post
        store.onCursor = { CursorRouter.shared.route($0) }
        store.start()
        DockPresence.shared.start()
        _store = State(initialValue: store)
    }

    var body: some Scene {
        Window("OpenRemote", id: SceneID.home) {
            HomeWindow()
                .environment(store)
                .labelLanguage(store.state.language)
        }
        .defaultSize(width: 900, height: 600)
        .commands {
            CommandGroup(after: .appInfo) {
                Button(Labels(language: store.state.language)("settings.check_now")) { Updates.checkNow() }
            }
        }

        WindowGroup("OpenRemote", id: SceneID.session, for: UInt64.self) { $session in
            SessionWindow(id: session)
                .environment(store)
                .labelLanguage(store.state.language)
        }
        .defaultSize(width: 1280, height: 800)

        Window("OpenRemote", id: SceneID.onboarding) {
            Onboarding()
                .environment(store)
                .labelLanguage(store.state.language)
        }
        .windowResizability(.contentSize)

        Window("OpenRemote", id: SceneID.guide) {
            GuideWindow()
                .environment(store)
                .labelLanguage(store.state.language)
        }
        .windowResizability(.contentSize)
        .windowLevel(.floating)
        .defaultLaunchBehavior(.suppressed)
        .restorationBehavior(.disabled)

        Settings {
            SettingsWindow()
                .environment(store)
                .labelLanguage(store.state.language)
        }

        MenuBarExtra {
            HostMenu()
                .environment(store)
                .labelLanguage(store.state.language)
        } label: {
            HostMenuIcon(indicator: store.state.hosting.indicator, activity: store.state.hosting.activity)
                .modifier(GuideOpener(key: store.state.guide.key))
                .onChange(of: store.state.host.enabled, initial: true) { _, hosting in
                    if CoreFactory.isLive {
                        LoginItem.follow(hosting: hosting)
                    }
                }
                .onChange(of: store.state.settings.checkForUpdates, initial: true) { _, checking in
                    if CoreFactory.isLive {
                        Updates.follow(checking: checking)
                    }
                }
        }
        .menuBarExtraStyle(.window)
    }
}
