import Foundation

extension Brand {
    /// The brand as the desktop engine reads it from the app's brand.json. What
    /// that file leaves out stays as this build has it.
    public init(desktop json: [String: Any], info: [String: Any] = [:]) {
        self.init(info: info)
        func text(_ key: String) -> String? {
            (json[key] as? String).map { $0.trimmingCharacters(in: .whitespaces) }.flatMap { $0.isEmpty ? nil : $0 }
        }
        func ink(_ key: String, _ usual: RGBHex) -> RGBHex { Ink.read(text(key))?.rgb ?? usual }
        id = text("id") ?? id
        name = text("name") ?? name
        customerApp = RawJSON.bool(json["customer_app"]) ?? customerApp
        // A brand without a tenant of its own is known to the hub by its id.
        hubTenant = text("hub_tenant") ?? (text("id") == nil ? hubTenant : id)
        defaultHubURL = text("hub_url") ?? defaultHubURL
        if json["symbols"] is [Any] { symbols = RawJSON.list(json["symbols"]).compactMap { $0 as? String } }
        theme = BrandTokens(id: id, name: name, customerApp: customerApp, hubTenant: hubTenant,
                            accentDark: ink("accent_dark", theme.accentDark), onAccentDark: ink("on_accent_dark", theme.onAccentDark),
                            accentLight: ink("accent_light", theme.accentLight), onAccentLight: ink("on_accent_light", theme.onAccentLight),
                            secondary: theme.secondary)
    }
}
