import Foundation
import SwiftUI

struct Labels: Sendable {
    private let bundle: Bundle

    init(language: String, bundle: Bundle = .main) {
        self.bundle = bundle.resourceURL.flatMap { Bundle(url: $0.appending(path: "\(language).lproj")) } ?? bundle
    }

    func callAsFunction(_ key: String) -> String {
        bundle.localizedString(forKey: key, value: nil, table: "Localizable")
    }
}

extension View {
    func labelLanguage(_ language: String) -> some View {
        environment(\.labels, Labels(language: language))
    }
}

extension EnvironmentValues {
    @Entry var labels = Labels(language: "")
    @Entry var progressDelay: TimeInterval = Tokens.Session.progressDelay
}
