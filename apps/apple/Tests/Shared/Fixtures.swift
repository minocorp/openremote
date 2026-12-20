import Foundation
@testable import OpenRemote

enum Fixtures {
    static let languages = ["ko", "en"]

    static var names: [String] {
        (try? FixtureCore.names(in: "en")) ?? []
    }

    static func state(_ name: String, language: String) throws -> AppState {
        try FixtureCore.load(name, language: language)
    }

    @MainActor
    static func store(_ name: String, language: String) throws -> (CoreStore, FixtureCore) {
        let core = try FixtureCore(named: name, language: language)
        let store = CoreStore(channel: core)
        store.start()
        return (store, core)
    }

    static func machine(_ build: (inout Machine) -> Void = { _ in }) -> Machine {
        var machine = Machine.with {
            $0.id = "nMacMiniCNTRL"
            $0.name = "Mac mini"
            $0.primaryAction = .connect("nMacMiniCNTRL")
        }
        build(&machine)
        return machine
    }
}
