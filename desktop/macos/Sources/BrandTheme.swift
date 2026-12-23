import DeskKit
import Foundation

/// The brand this app was built for. The engine reads it from brand.json inside
/// the app; without one it is the plain open build.
struct DesktopBrandProfile {
    var brand: Brand
    var updateFeed: String
    var version: String
    var versionCode: UInt64

    static let active = DesktopBrandProfile(DesktopEngine.brand())

    init(_ json: [String: Any]) {
        brand = Brand(desktop: json, info: Bundle.main.infoDictionary ?? [:])
        let given = (json["update_feed_url"] as? String ?? "").trimmingCharacters(in: .whitespaces)
        // One brand.json is made for every desktop and names the Windows packages. A Mac must never be offered those.
        let feed = given.replacingOccurrences(of: "/pkg/windows/", with: "/pkg/macos/")
        let hub = brand.defaultHubURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        updateFeed = !feed.isEmpty ? feed : hub.isEmpty ? "" : "\(hub)/pkg/macos/latest.json"
        version = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? (json["app_version"] as? String) ?? "1.0.0"
        versionCode = (json["app_version_code"] as? NSNumber)?.uint64Value ?? 0
        // A brand may start in the colour-blind palette. A choice made in Settings wins.
        if RawJSON.bool(json["colour_blind_default"]) == true { UserDefaults.standard.register(defaults: [Theme.colourBlindKey: true]) }
    }
}
