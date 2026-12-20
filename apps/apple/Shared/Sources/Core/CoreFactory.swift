import Foundation
import OSLog

@MainActor
enum CoreFactory {
    static let fixtureKey = "fixture"
    static let fixtureLanguageKey = "fixtureLanguage"

    static var isLive: Bool {
        UserDefaults.standard.string(forKey: fixtureKey) == nil
    }

    static func makeStore(defaults: UserDefaults = .standard) -> CoreStore {
        let language = defaults.string(forKey: fixtureLanguageKey) ?? "en"
        return CoreStore(channel: channel(fixture: defaults.string(forKey: fixtureKey), language: language))
    }

    static func preview(_ fixture: String, language: String = "en") -> CoreStore {
        let store = CoreStore(channel: channel(named: fixture, language: language))
        store.start()
        return store
    }

    private static func channel(fixture: String?, language: String) -> CoreChannel {
        if let fixture {
            return channel(named: fixture, language: language)
        }
        if let core = OpenRemoteCore() {
            return core
        }
        Logger(subsystem: "ai.minocorp.openremote", category: "shell").fault("the core did not start")
        return FixtureCore(state: AppState())
    }

    private static func channel(named name: String, language: String) -> FixtureCore {
        (try? FixtureCore(named: name, language: language)) ?? FixtureCore(state: AppState())
    }
}
