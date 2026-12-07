import DeskKit
import Foundation
import UserNotifications

@MainActor
enum NewsReleaseAlerts {
    static let enabledKey = "newsReleaseAlertsEnabled"
    static let importanceKey = "newsReleaseAlertsImportance"
    private static let seenKey = "newsReleaseAlertsDelivered"
    private static var inFlight = Set<String>()
    private static var preferenceRevision = UUID()

    static var importance: String {
        normalizedImportance(UserDefaults.standard.string(forKey: importanceKey))
    }

    static func normalizedImportance(_ value: String?) -> String {
        switch value {
        case "all", "low": return "all"
        case "medium_high", "medium": return "medium_high"
        default: return "high"
        }
    }

    static func preferences() async -> [String: Any] {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        let permission: String
        switch settings.authorizationStatus {
        case .authorized, .provisional, .ephemeral: permission = "granted"
        case .denied: permission = "denied"
        case .notDetermined: permission = "not_requested"
        @unknown default: permission = "unavailable"
        }
        if permission != "granted" { UserDefaults.standard.set(false, forKey: enabledKey) }
        return ["enabled": UserDefaults.standard.bool(forKey: enabledKey) && permission == "granted",
                "importance": importance, "permission": permission]
    }

    static func setPreferences(enabled: Bool, importance: String) async throws -> [String: Any] {
        guard ["all", "medium_high", "high"].contains(importance) else { throw HubError(status: 400, message: "Choose a valid news alert importance.") }
        let defaults = UserDefaults.standard
        let wasEnabled = defaults.bool(forKey: enabledKey)
        preferenceRevision = UUID()
        let revision = preferenceRevision
        defaults.set(importance, forKey: importanceKey)
        if !enabled { defaults.set(false, forKey: enabledKey) }
        if enabled && !wasEnabled {
            let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
            guard preferenceRevision == revision else { return await preferences() }
            defaults.set(granted, forKey: enabledKey)
        }
        let response = await preferences()
        if preferenceRevision == revision, response["permission"] as? String != "granted" { defaults.set(false, forKey: enabledKey) }
        return response
    }

    static func delivered(_ id: String) -> Bool { (UserDefaults.standard.stringArray(forKey: seenKey) ?? []).contains(id) }
    static func deliver(id: String, title: String, body: String) async throws {
        guard !delivered(id), inFlight.insert(id).inserted else { return }
        defer { inFlight.remove(id) }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        content.categoryIdentifier = "gd_news_release"
        try await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
        var seen = UserDefaults.standard.stringArray(forKey: seenKey) ?? []
        seen.removeAll { $0 == id }; seen.append(id)
        UserDefaults.standard.set(Array(seen.suffix(512)), forKey: seenKey)
    }
}
