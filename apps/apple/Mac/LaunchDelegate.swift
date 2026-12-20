import AppKit

@MainActor
final class LaunchDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        if Self.launchedAsLoginItem(by: NSAppleEventManager.shared().currentAppleEvent) {
            NSApp.windows.filter(\.canBecomeMain).forEach { $0.close() }
        }
        DockPresence.follow()
    }

    nonisolated static func launchedAsLoginItem(by event: NSAppleEventDescriptor?) -> Bool {
        event?.eventID == kAEOpenApplication
            && event?.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }
}
