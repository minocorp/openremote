import SwiftUI

enum AppVersion {
    static var current: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }
}

extension EnvironmentValues {
    @Entry var appVersion: String = AppVersion.current
}
