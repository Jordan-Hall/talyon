import Foundation
import UserNotifications

/// Shows a notification when an alert on a drawing fires.
enum SmartAlertNotice {
    /// Asks once; after that it only says what was chosen.
    static func allow() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    static func tell(id: String, title: String, body: String) async {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "smart-\(id)", content: content, trigger: nil))
    }
}
