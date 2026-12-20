import Foundation
import UserNotifications

@MainActor
final class NoticePoster: NSObject, UNUserNotificationCenterDelegate {
    nonisolated static let intentsKey = "intents"
    private weak var store: CoreStore?
    private var categories: Set<UNNotificationCategory> = []

    init(store: CoreStore) {
        self.store = store
        super.init()
        UNUserNotificationCenter.current().delegate = self
    }

    func post(_ notice: Notice) {
        if !notice.actions.isEmpty {
            categories.insert(Self.category(for: notice.actions))
            UNUserNotificationCenter.current().setNotificationCategories(categories)
        }
        Task {
            let center = UNUserNotificationCenter.current()
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
            let request = UNNotificationRequest(identifier: notice.id, content: Self.content(for: notice), trigger: nil)
            try? await center.add(request)
        }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let content = response.notification.request.content
        guard let intent = Self.intent(answering: response.actionIdentifier, in: content.userInfo) else { return }
        await send(intent)
    }

    nonisolated static func content(for notice: Notice) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        if notice.urgent {
            content.sound = .default
        }
        if !notice.actions.isEmpty {
            content.categoryIdentifier = category(for: notice.actions).identifier
            content.userInfo = [intentsKey: notice.actions.map { (try? $0.send.serializedBytes()) ?? Data() }]
        }
        return content
    }

    nonisolated static func category(for actions: [NoticeAction]) -> UNNotificationCategory {
        UNNotificationCategory(
            identifier: actions.map(\.text).joined(separator: "\n"),
            actions: actions.enumerated().map { index, action in
                UNNotificationAction(identifier: String(index), title: action.text, options: [])
            },
            intentIdentifiers: []
        )
    }

    nonisolated static func intent(answering action: String, in info: [AnyHashable: Any]) -> Intent? {
        guard let index = Int(action), let sent = info[intentsKey] as? [Data], sent.indices.contains(index) else {
            return nil
        }
        return try? Intent(serializedBytes: sent[index])
    }

    private func send(_ intent: Intent) {
        store?.send(intent)
    }
}
