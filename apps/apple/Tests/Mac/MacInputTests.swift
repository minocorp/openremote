import AppKit
import Testing
@testable import OpenRemote

struct MacInputTests {
    @Test("A modifier key is down while its flag is set")
    func modifierFollowsFlag() {
        #expect(MacInput.isDown(code: 0x37, flags: .command))
        #expect(!MacInput.isDown(code: 0x37, flags: []))
        #expect(MacInput.isDown(code: 0x3C, flags: .shift))
        #expect(MacInput.isDown(code: 0x39, flags: .capsLock))
        #expect(!MacInput.isDown(code: 0x00, flags: .command))
    }

    @Test("Scroll phases keep the gesture and momentum apart")
    func scrollPhasesStayApart() {
        #expect(MacInput.phase(.began, momentum: []) == .began)
        #expect(MacInput.phase(.changed, momentum: []) == .changed)
        #expect(MacInput.phase(.ended, momentum: []) == .ended)
        #expect(MacInput.phase([], momentum: .began) == .momentumBegan)
        #expect(MacInput.phase([], momentum: .changed) == .momentumChanged)
        #expect(MacInput.phase([], momentum: .ended) == .momentumEnded)
        #expect(MacInput.phase([], momentum: []) == .unspecified)
    }

    @MainActor
    @Test("The cursor follows the shapes the host sends and hides when told")
    func cursorFollowsHost() {
        let controller = CursorController()
        #expect(!controller.apply(.with { $0.shape = .with { $0.id = 1 } }))
        #expect(controller.apply(.with { $0.set = .with { $0.id = 1; $0.visible = true } }))
        #expect(controller.current == .arrow)
        #expect(controller.apply(.with { $0.set = .with { $0.id = 1; $0.visible = false } }))
        #expect(controller.current != .arrow)
    }
}
