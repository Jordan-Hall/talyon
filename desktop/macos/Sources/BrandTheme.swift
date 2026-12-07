import SwiftUI

struct DesktopBrandProfile: Decodable {
    let id: String
    let name: String
    let hubTenant: String
    let hubUrl: String
    let appId: String
    let customerApp: Bool
    let accentDark: String
    let onAccentDark: String
    let accentLight: String
    let onAccentLight: String
    let colourBlindDefault: Bool
    let symbols: [String]
    let logoPath: String?
    let wordmarkPath: String?
    let publisher: String?
    let websiteUrl: String?
    let updateFeedUrl: String?
    let appVersion: String?
    let appVersionCode: UInt64?

    enum CodingKeys: String, CodingKey {
        case id, name, symbols, publisher
        case hubTenant = "hub_tenant"
        case hubUrl = "hub_url"
        case appId = "app_id"
        case customerApp = "customer_app"
        case accentDark = "accent_dark"
        case onAccentDark = "on_accent_dark"
        case accentLight = "accent_light"
        case onAccentLight = "on_accent_light"
        case colourBlindDefault = "colour_blind_default"
        case logoPath = "logo_path"
        case wordmarkPath = "wordmark_path"
        case websiteUrl = "website_url"
        case updateFeedUrl = "update_feed_url"
        case appVersion = "app_version"
        case appVersionCode = "app_version_code"
    }

    static let openCoreFallback = DesktopBrandProfile(
        id: "kedge",
        name: "Kedge",
        hubTenant: "",
        hubUrl: "",
        appId: "org.kedge.desktop",
        customerApp: false,
        accentDark: "#D9A441",
        onAccentDark: "#0B0F14",
        accentLight: "#8A6212",
        onAccentLight: "#FFFFFF",
        colourBlindDefault: false,
        symbols: ["XAUUSD", "BTCUSD", "EURUSD", "US100", "GER40"],
        logoPath: nil,
        wordmarkPath: nil,
        publisher: "Kedge",
        websiteUrl: nil,
        updateFeedUrl: nil,
        appVersion: "1.0.0",
        appVersionCode: 10000
    )

    static func loadActive() -> DesktopBrandProfile {
        let raw = GDDesktopClient.shared.brandJSON()
        guard let data = raw.data(using: .utf8),
              let decoded = try? JSONDecoder().decode(DesktopBrandProfile.self, from: data)
        else {
            return .openCoreFallback
        }
        return decoded
    }

    var accentColor: Color { Color(hex: accentDark) }
}

extension Color {
    init(hex: String) {
        let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        var rgb: UInt64 = 0
        Scanner(string: clean).scanHexInt64(&rgb)
        let r = Double((rgb >> 16) & 0xFF) / 255.0
        let g = Double((rgb >> 8) & 0xFF) / 255.0
        let b = Double(rgb & 0xFF) / 255.0
        self.init(red: r, green: g, blue: b)
    }
}
