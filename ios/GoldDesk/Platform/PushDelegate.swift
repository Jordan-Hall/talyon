import UIKit
import UserNotifications

/// APNs callbacks, which UIKit delivers only to an application delegate.
/// A push from gd-hub carries only an event id and a one-line summary; the
/// app answers it by fetching `/v1/signals?since=`.
final class PushDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    /// Set by the app once its hub session exists.
    static weak var hub: HubModel?

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler(notification.request.content.categoryIdentifier == "gd_news_release" ? [.banner, .list, .sound] : [])
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in await PushDelegate.hub?.registerDevice(deviceToken) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        // Until the build carries the push entitlement this always fails.
        // The stream still works while the app is open.
        Task { @MainActor in PushDelegate.hub?.pushRegistrationFailed(error) }
    }

    func application(_ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any],
                     fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void) {
        Task { @MainActor in
            await PushDelegate.hub?.catchUp()
            completionHandler(.newData)
        }
    }
}
