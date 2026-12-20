import AppKit
import Testing
@testable import OpenRemote

@MainActor
struct HostIndicatorTests {
    @Test("The menu bar icon changes only while the core says a device is connected and both icons exist")
    func menuBarIconFollowsTheIndicator() {
        let idle = HostMenuIcon.symbol(.idle)
        let connected = HostMenuIcon.symbol(.connected)
        #expect(idle != connected)
        #expect(HostMenuIcon.symbol(.unspecified) == idle)
        for symbol in [idle, connected] {
            #expect(NSImage(systemSymbolName: symbol, accessibilityDescription: nil) != nil, "\(symbol)")
        }
    }

    @Test("The host fixtures light the indicator while a device views or controls and say who in the core's words", arguments: Fixtures.languages)
    func hostFixturesLightTheIndicator(_ language: String) throws {
        let idle = try Fixtures.state("host-idle", language: language)
        let controlled = try Fixtures.state("host-session", language: language)
        let viewed = try Fixtures.state("host-session-view", language: language)
        #expect(idle.hosting.indicator == .idle)
        #expect(controlled.hosting.indicator == .connected)
        #expect(viewed.hosting.indicator == .connected)
        #expect(!controlled.host.hasCurrent)
        #expect(!controlled.hosting.activity.isEmpty)
        #expect(controlled.hosting.activity != idle.hosting.activity)
    }
}
