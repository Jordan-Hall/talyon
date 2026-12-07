import Foundation

/// White label. One codebase, one engine, one set of screens; a brand changes
/// only its name, its accent and which markets it shows. The target's
/// Info.plist names the brand by id (`GDBrandId`, set per target in
/// ios/project.yml, the way an Android flavour names its brand), and the id
/// picks the brand's theme from design/tokens.json through the generated
/// Tokens.swift. A new brand is a tokens entry, a target block and its
/// assets, never Swift (docs/IOS.md).
public struct Brand: Equatable {
    /// The brand's id in design/tokens.json: "golddesk" (Talyon) or "tmt".
    public var id: String
    public var name: String
    /// The accent and its on-colours, dark and light, from the tokens.
    public var theme: BrandTokens
    /// Display names of the markets this build shows. Empty means every market.
    public var symbols: [String]
    /// A client build: no desk of the owner's is assumed.
    public var customerApp: Bool
    /// Whether the in-app engine may reach a broker through an MT5 terminal bridge.
    public var supportsTerminalBridge: Bool
    /// The desk this build connects to unless the user enters another.
    public var defaultDeskURL: String
    /// The brand's tenant id on gd-hub (docs/HUB.md), sent with every sign-in.
    public var hubTenant: String
    /// The gd-hub this build signs in to unless the user enters another
    /// (`GDHubURL`). Empty: no hub, and every hub screen stays hidden.
    public var defaultHubURL: String

    /// The brand a build without a known `GDBrandId` falls back to.
    public static let fallbackId = "golddesk"
    public static let defaultSymbols = ["XAUUSD", "BTCUSD", "DXY"]

    public static var fallback: Brand { Brand(info: [:]) }

    public init(info: [String: Any]) {
        func text(_ key: String) -> String? {
            (info[key] as? String).map { $0.trimmingCharacters(in: .whitespaces) }.flatMap { $0.isEmpty ? nil : $0 }
        }
        func flag(_ key: String, _ fallback: Bool) -> Bool {
            if let b = info[key] as? Bool { return b }
            if let s = info[key] as? String { return ["yes", "true", "1"].contains(s.lowercased()) }
            return fallback
        }
        let theme = Tokens.brand(id: text("GDBrandId") ?? Brand.fallbackId)
            ?? Tokens.brand(id: Brand.fallbackId)
            ?? Tokens.brands[0]
        self.id = theme.id
        self.name = theme.name
        self.theme = theme
        self.symbols = BrandSymbols.parse(text("GDBrandSymbols") ?? Brand.defaultSymbols.joined(separator: ","))
        self.customerApp = theme.customerApp
        self.supportsTerminalBridge = false
        self.defaultDeskURL = text("GDDeskURL") ?? ""
        self.hubTenant = theme.hubTenant
        self.defaultHubURL = text("GDHubURL") ?? ""
    }
}
