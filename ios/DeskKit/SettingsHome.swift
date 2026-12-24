import Foundation

// The front of Settings: named groups of rows, each with what it is set to
// now. The search reads SettingsIndex; this only says how the front is laid out.

/// One row on the front of Settings: a page, or one setting on a page.
public struct SettingsRow: Equatable, Identifiable {
    public enum Target: Equatable { case page(Page), setting(String) }
    public var title: String
    public var icon: String
    public var target: Target
    public var id: String { title }

    init(_ title: String, _ icon: String, _ target: Target) { self.title = title; self.icon = icon; self.target = target }

    /// Where the row leads.
    public var page: Page {
        switch target {
        case let .page(page): return page
        case let .setting(id): return SettingsIndex.setting(id)?.page ?? .settings
        }
    }
}

public struct SettingsGroup: Equatable, Identifiable {
    public var title: String
    public var rows: [SettingsRow]
    public var id: String { title }
}

public enum SettingsHome {
    public static let groups: [SettingsGroup] = [
        SettingsGroup(title: "Trading accounts", rows: [
            SettingsRow("Accounts", "arrow.left.arrow.right", .page(.accounts)),
            SettingsRow("Add an account", "plus.circle", .setting("accounts.add")),
            SettingsRow("Arm or disarm", "power", .setting("accounts.arm")),
        ]),
        SettingsGroup(title: "You", rows: [
            SettingsRow("Your sign-in", "person.crop.circle", .page(.profile)),
            SettingsRow("Password", "lock", .setting("profile.password")),
            SettingsRow("Two-step sign-in", "lock.shield", .setting("profile.twostep")),
            SettingsRow("Assistants and computers", "desktopcomputer", .setting("profile.tokens")),
            SettingsRow("Your data", "hand.raised", .setting("profile.data")),
        ]),
        SettingsGroup(title: "Trading", rows: [
            SettingsRow("Non-negotiables", "checkmark.shield", .page(.rules)),
            SettingsRow("Trade management", "slider.horizontal.3", .page(.management)),
            SettingsRow("Account Guardian", "shield", .page(.guardian)),
            SettingsRow("Chart settings", "chart.bar.xaxis", .page(.chartSettings)),
        ]),
        SettingsGroup(title: DeviceWords.mine, rows: [
            SettingsRow("Notifications", "bell", .page(.notifications)),
            SettingsRow("Appearance", "circle.lefthalf.filled", .page(.appearance)),
            SettingsRow("Engine and connection", "bolt.horizontal.circle", .page(.engine)),
        ] + phone),
        SettingsGroup(title: "Help", rows: [
            SettingsRow("Connection check", "stethoscope", .setting("engine.check")),
            SettingsRow("About", "info.circle", .page(.about)),
        ]),
    ]

    #if os(iOS)
    private static let phone = [SettingsRow("App lock", "lock.iphone", .setting("appearance.lock"))]
    #else
    private static let phone: [SettingsRow] = []
    #endif
}

/// What a settings page is set to now, short enough for one line.
public enum SettingsWords {
    public static func arming(armed: Bool?, paper: Bool, any: Bool) -> String {
        if !any { return "Add an MT5 or paper account" }
        if paper { return "Paper account: pretend money" }
        switch armed {
        case true?: return "Armed: orders can be sent"
        case false?: return "Disarmed: nothing can be sent"
        case nil: return "Not connected"
        }
    }

    public static func accounts(mt5: Int, paper: Int) -> String {
        if mt5 + paper == 0 { return "No account yet" }
        return [mt5 > 0 ? "\(mt5) MT5" : nil, paper > 0 ? "\(paper) paper" : nil].compactMap { $0 }.joined(separator: " \u{00B7} ")
    }

    public static func signIn(_ email: String?) -> String {
        guard let email, !email.isEmpty else { return "Not signed in" }
        return "Signed in as \(email)"
    }

    public static func chart(oneClick: Bool, bar: TradeBarPlace) -> String {
        let place: String
        switch bar {
        case .top: place = "Buy and Sell at the top"
        case .bottom: place = "Buy and Sell at the bottom"
        case .chart: place = "Buy and Sell on the chart"
        case .hidden: place = "Buy and Sell hidden"
        }
        return "1-click \(oneClick ? "on" : "off") \u{00B7} \(place)"
    }

    public static func news(on: Bool, importance: String) -> String {
        guard on else { return "News alerts off" }
        switch importance {
        case "all": return "News alerts: all releases"
        case "medium_high": return "News alerts: medium and high"
        default: return "News alerts: high only"
        }
    }

    public static func appearance(theme: String, colourBlind: Bool) -> String {
        "\(theme) \u{00B7} \(colourBlind ? "Colour-blind palette" : "Green and red")"
    }
}
