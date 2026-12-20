import Foundation
import Testing
@testable import OpenRemote

struct FixtureTests {
    static func callouts(in state: AppState) -> [Callout] {
        let problems = [state.hasProblem ? state.problem : nil, state.pairing.hasProblem ? state.pairing.problem : nil]
            + state.machines.map { $0.hasProblem ? $0.problem : nil }
            + state.sessions.map { $0.hasNotice ? $0.notice : nil }
        let endings = state.machines.filter(\.hasEnding).map { Callout($0.ending.cause) }
        return problems.compactMap { $0 }.map(Callout.init) + state.hiddenMachines.map(Callout.init) + endings
    }

    @Test("Both languages carry the same fixtures")
    func bothLanguagesCarryTheSameFixtures() throws {
        #expect(!Fixtures.names.isEmpty)
        #expect(try FixtureCore.names(in: "ko") == FixtureCore.names(in: "en"))
    }

    @Test("Every fixture decodes in both languages and names the language of its words", arguments: Fixtures.names)
    func everyFixtureDecodes(_ name: String) throws {
        for language in Fixtures.languages {
            #expect(try Fixtures.state(name, language: language).language == language)
        }
    }

    @Test("Every problem and every button the shell draws arrives with its words", arguments: Fixtures.names)
    func problemsArriveWithWords(_ name: String) throws {
        for language in Fixtures.languages {
            for callout in Self.callouts(in: try Fixtures.state(name, language: language)) {
                #expect(!callout.title.isEmpty)
                #expect(callout.remedy.map { !$0.text.isEmpty } ?? true)
            }
        }
    }

    @Test("Every card, session, step and host line arrives with its words", arguments: Fixtures.names)
    func screensArriveWithWords(_ name: String) throws {
        for language in Fixtures.languages {
            let state = try Fixtures.state(name, language: language)
            for card in state.machines.map(\.card) {
                #expect(![card.status, card.label, card.tooltip].contains(""))
            }
            for session in state.sessions {
                #expect(!session.screenLabel.isEmpty)
                #expect(!session.stage.text.isEmpty)
            }
            for step in state.setup.steps {
                #expect(![step.title, step.sentence].contains(""))
            }
            #expect(state.hasHost == !state.hosting.activity.isEmpty)
            #expect(state.hosting.approvals.count == state.host.approvalRequests.count)
        }
    }

    @Test("Every ending on a card dismisses a session that no longer has a window", arguments: Fixtures.names)
    func endingsDismissSessionsWithoutWindows(_ name: String) throws {
        for language in Fixtures.languages {
            let state = try Fixtures.state(name, language: language)
            let windows = state.sessions.map(\.id)
            for machine in state.machines where machine.hasEnding {
                #expect(!windows.contains(machine.ending.dismiss.dismissSession), "\(name)")
            }
        }
    }

    @Test("Every ended fixture closes its window and puts its words on the card")
    func endedFixturesLeaveOnlyTheCard() throws {
        for name in Fixtures.names.filter({ $0.hasPrefix("session-ended-") }) {
            let state = try Fixtures.state(name, language: "en")
            #expect(state.sessions.isEmpty, "\(name)")
            #expect(state.machines.first?.hasEnding == true, "\(name)")
        }
    }

    @Test("Every window closes through its own session", arguments: Fixtures.names)
    func windowsCloseThroughTheirSession(_ name: String) throws {
        for session in try Fixtures.state(name, language: "en").sessions {
            let own: [Intent] = [.with { $0.cancelConnect = session.id }, .with { $0.disconnect = session.id }]
            #expect(own.contains(session.close), "\(name)")
        }
    }

    @Test(
        "A window takes input only while the core says so",
        arguments: [
            ("session-starting", InputCapture.unspecified),
            ("session-awaiting-approval", .unspecified),
            ("session-streaming", .window),
            ("session-full-keyboard", .fullKeyboard),
            ("session-streaming-view-only", .unspecified),
            ("session-reconnecting", .unspecified),
        ]
    )
    func capturePerFixture(_ name: String, _ capture: InputCapture) throws {
        let session = try #require(Fixtures.state(name, language: "en").sessions.first)
        #expect(session.capture == capture)
    }

    @Test(
        "The home draws the layout the core chose",
        arguments: [
            ("home-many", HomeLayout.grid),
            ("home-empty", .empty),
            ("home-unreachable", .empty),
            ("problem-tailscale-stopped", .problem),
            ("problem-host-not-manageable", .problem),
            ("pairing-empty", .pairing),
            ("pairing-checking", .pairing),
        ]
    )
    func homeLayoutPerFixture(_ name: String, _ layout: HomeLayout) throws {
        for language in Fixtures.languages {
            #expect(try Fixtures.state(name, language: language).home == layout)
        }
    }

    @Test("Every fixture names its home layout and brings setup steps only while hosting is on", arguments: Fixtures.names)
    func everyFixtureNamesItsHomeAndStepsFollowHosting(_ name: String) throws {
        let state = try Fixtures.state(name, language: "en")
        #expect(state.home != .unspecified)
        #expect(state.host.enabled || state.setup.steps.isEmpty)
    }

    @Test("The fixtures cover every session phase")
    func fixturesCoverEveryPhase() throws {
        var phases = Set<String>()
        for name in Fixtures.names {
            for session in try Fixtures.state(name, language: "en").sessions {
                switch session.phase.phase {
                case .starting: phases.insert("starting")
                case .authenticating: phases.insert("authenticating")
                case .awaitingApproval: phases.insert("awaiting_approval")
                case .awaitingTakeOver: phases.insert("awaiting_take_over")
                case .streaming: phases.insert("streaming")
                case .reconnecting: phases.insert("reconnecting")
                case nil: break
                }
            }
        }
        #expect(phases.count == 6)
    }

    @Test("A session window is titled after its computer and backed by its last screen", arguments: Fixtures.names)
    func sessionsCarryTheirComputer(_ name: String) throws {
        for language in Fixtures.languages {
            let state = try Fixtures.state(name, language: language)
            for session in state.sessions {
                let machine = try #require(state.machines.first { $0.id == session.machine })
                #expect(session.title == machine.name)
                #expect(session.thumbnailPath == machine.thumbnailPath)
            }
        }
    }

    @Test("The files panel gets one bar for every transfer still moving")
    func filesPanelGetsOneBar() throws {
        for language in Fixtures.languages {
            let session = try #require(Fixtures.state("session-files", language: language).sessions.first)
            #expect(session.hasFilesProgress)
            #expect(!session.filesProgress.title.isEmpty)
            #expect(session.filesProgress.doneBytes < session.filesProgress.totalBytes)
            #expect(session.transfers.filter { !$0.title.isEmpty }.count == 1)
        }
    }

    @Test("The fixtures cover home, settings, onboarding and the host indicator")
    func fixturesCoverEveryScreen() {
        let names = Fixtures.names
        for prefix in ["home-", "settings-", "onboarding-", "host-", "session-", "problem-"] {
            #expect(names.contains { $0.hasPrefix(prefix) })
        }
    }

    @Test("Fixture thumbnails resolve to files beside the fixtures in both languages")
    func thumbnailsResolve() throws {
        for language in Fixtures.languages {
            let paths = try Fixtures.state("home-many", language: language).machines.map(\.thumbnailPath).filter { !$0.isEmpty }
            #expect(!paths.isEmpty)
            for path in paths {
                #expect(FileManager.default.fileExists(atPath: path))
            }
        }
    }
}
