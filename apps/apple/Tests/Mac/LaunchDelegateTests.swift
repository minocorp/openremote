import AppKit
import Testing
@testable import OpenRemote

struct LaunchDelegateTests {
    @Test("Only an open-application event marked as a login item counts as a login launch")
    func loginLaunchNeedsTheMark() {
        #expect(LaunchDelegate.launchedAsLoginItem(by: Self.event(kAEOpenApplication, mark: keyAELaunchedAsLogInItem)))
        #expect(!LaunchDelegate.launchedAsLoginItem(by: Self.event(kAEOpenApplication, mark: nil)))
        #expect(!LaunchDelegate.launchedAsLoginItem(by: Self.event(kAEReopenApplication, mark: keyAELaunchedAsLogInItem)))
        #expect(!LaunchDelegate.launchedAsLoginItem(by: Self.event(kAEOpenApplication, mark: keyAELaunchedAsServiceItem)))
        #expect(!LaunchDelegate.launchedAsLoginItem(by: nil))
    }

    private static func event(_ id: AEEventID, mark: OSType?) -> NSAppleEventDescriptor {
        let event = NSAppleEventDescriptor(
            eventClass: AEEventClass(kCoreEventClass),
            eventID: id,
            targetDescriptor: nil,
            returnID: AEReturnID(kAutoGenerateReturnID),
            transactionID: AETransactionID(kAnyTransactionID)
        )
        if let mark {
            event.setParam(NSAppleEventDescriptor(enumCode: mark), forKeyword: keyAEPropData)
        }
        return event
    }
}
