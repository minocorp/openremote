import Sparkle

@MainActor
enum Updates {
    private static let controller = SPUStandardUpdaterController(
        startingUpdater: true,
        updaterDelegate: nil,
        userDriverDelegate: nil
    )

    static func follow(checking: Bool) {
        controller.updater.automaticallyChecksForUpdates = checking
    }

    static func checkNow() {
        controller.checkForUpdates(nil)
    }
}
