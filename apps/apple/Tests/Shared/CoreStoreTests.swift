import QuartzCore
import Testing
@testable import OpenRemote

@MainActor
struct CoreStoreTests {
    @Test("The store keeps the latest snapshot and hands notices, links and cursors to the shell")
    func storeRoutesMessages() {
        let state = AppState.with { $0.machines = [Fixtures.machine()] }
        let core = FixtureCore(messages: [
            .with { $0.state = AppState() },
            .with { $0.state = state },
            .with { $0.notice = .with { $0.title = "Received 1 file"; $0.transferDone = .with { $0.session = 7 } } },
            .with { $0.openURL = "https://example.com/help" },
            .with { $0.cursor = .with { $0.session = 7 } },
        ])
        let store = CoreStore(channel: core)
        var notices: [Notice] = []
        var links: [String] = []
        var cursors: [CursorUpdate] = []
        store.onNotice = { notices.append($0) }
        store.onOpenURL = { links.append($0) }
        store.onCursor = { cursors.append($0) }
        store.start()
        #expect(store.state == state)
        #expect(notices.count == 1)
        #expect(links == ["https://example.com/help"])
        #expect(cursors.map(\.session) == [7])
    }

    @Test("A remedy that carries an intent sends it, a close sends nothing and a host key opens its details")
    func remediesFollowTheirAction() {
        let core = FixtureCore(state: AppState())
        let store = CoreStore(channel: core)
        #expect(store.perform(.with { $0.send = .connect("nMacMiniCNTRL") }) == .finished)
        #expect(store.perform(.with { $0.close = .init() }) == .finished)
        let details = HostKeyDetails.with {
            $0.pinned = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"
            $0.forget = .forgetHostKey("nMacMiniCNTRL")
        }
        #expect(store.perform(.with { $0.hostKey = details }) == .hostKey(details))
        #expect(core.sent == [.connect("nMacMiniCNTRL")])
    }

    @Test(
        "Closing a window sends the close the core gave its session, and a session that left the list sends nothing",
        arguments: [
            ("session-starting", Intent.with { $0.cancelConnect = 7 }),
            ("session-awaiting-take-over", Intent.with { $0.cancelConnect = 7 }),
            ("session-streaming", Intent.with { $0.disconnect = 7 }),
            ("session-reconnecting", Intent.with { $0.disconnect = 7 }),
        ]
    )
    func closingWindows(_ name: String, _ close: Intent) throws {
        let (store, core) = try Fixtures.store(name, language: "en")
        store.closeWindow(of: 7)
        #expect(core.sent == [close])
        let (endedStore, endedCore) = try Fixtures.store("session-ended-host-ended", language: "en")
        endedStore.closeWindow(of: 7)
        #expect(endedCore.sent.isEmpty)
    }

    @Test("A notice posts under its own id, rings when urgent and carries each button's intent back")
    func noticesCarryTheirButtons() throws {
        let decide = Intent.decideApproval(Data(repeating: 7, count: 32), approve: true)
        let deny = Intent.decideApproval(Data(repeating: 7, count: 32), approve: false)
        let notice = Notice.with {
            $0.title = "alice’s iPad wants to connect · 482 913"
            $0.id = "approval-07070707070707070707070707070707"
            $0.urgent = true
            $0.actions = [
                .with {
                    $0.text = "Approve"
                    $0.send = decide
                },
                .with {
                    $0.text = "Deny"
                    $0.send = deny
                },
            ]
        }
        let content = NoticePoster.content(for: notice)
        let category = NoticePoster.category(for: notice.actions)
        #expect(content.title == notice.title)
        #expect(content.sound != nil)
        #expect(content.categoryIdentifier == category.identifier)
        #expect(category.actions.map(\.title) == ["Approve", "Deny"])
        let answers = category.actions.map { NoticePoster.intent(answering: $0.identifier, in: content.userInfo) }
        #expect(answers == [decide, deny])
        #expect(NoticePoster.intent(answering: "com.apple.UNNotificationDefaultActionIdentifier", in: content.userInfo) == nil)
        let quiet = NoticePoster.content(for: .with { $0.title = "Mac mini is on" })
        #expect(quiet.sound == nil)
        #expect(quiet.categoryIdentifier.isEmpty)
    }

    @Test("Surfaces go straight to the core, and input only while the core says the window takes it")
    func inputAndSurfacesGoToCore() {
        let core = FixtureCore(state: AppState())
        let store = CoreStore(channel: core)
        let link = SurfaceLink(session: 7, store: store)
        let layer = CAMetalLayer()
        link.update(layer: layer, points: CGSize(width: 100, height: 50), scale: 2)
        link.update(layer: layer, points: CGSize(width: 200, height: 50), scale: 2)
        #expect(core.surfaces[7] == SurfaceSize(points: CGSize(width: 200, height: 50), scale: 2))
        #expect(layer.drawableSize == CGSize(width: 400, height: 100))
        link.send(.key(4, down: true))
        #expect(core.inputs.isEmpty)
        link.capture = .window
        link.send(.key(4, down: true))
        link.capture = .unspecified
        link.send(.key(4, down: false))
        link.release()
        #expect(
            core.inputs == [
                FixtureCore.SentInput(session: 7, input: .key(4, down: true)),
                FixtureCore.SentInput(session: 7, input: .releaseAll()),
            ]
        )
        link.detach()
        #expect(core.surfaces[7] == nil)
    }
}
