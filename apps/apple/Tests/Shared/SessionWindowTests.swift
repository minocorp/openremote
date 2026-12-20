import CoreGraphics
import Testing
@testable import OpenRemote

struct SessionWindowTests {
    @Test("The surface size is measured in pixels with the scale in thousandths")
    func surfaceSizeInPixels() {
        let size = SurfaceSize(points: CGSize(width: 640.4, height: 400), scale: 2)
        #expect(size.width == 1281)
        #expect(size.height == 800)
        #expect(size.scaleMilli == 2000)
    }

    @Test("Surface points scale into pixels and buttons map from their numbers")
    func surfacePointsScale() {
        #expect(InputCollector.pixels(CGPoint(x: 10, y: 20.5), scale: 2) == CGPoint(x: 20, y: 41))
        #expect(InputCollector.button(number: 0) == .left)
        #expect(InputCollector.button(number: 2) == .middle)
        #expect(InputCollector.button(number: 4) == .forward)
        #expect(InputCollector.button(number: 9) == .unspecified)
    }

    @Test("The host approvals pair each sentence with the request key it decides")
    func approvalsPairWithTheirKeys() throws {
        let state = try Fixtures.state("settings-approval-request", language: "en")
        let approvals = state.approvals
        #expect(!approvals.isEmpty)
        #expect(approvals.map(\.key) == state.host.approvalRequests.map(\.keySha256))
        #expect(approvals.map(\.approval) == state.hosting.approvals)
    }
}
