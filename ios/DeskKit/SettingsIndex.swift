import Foundation

/// One setting, by the words on the screen it is on.
public struct Setting: Equatable, Hashable, Identifiable {
    /// What its place on the page is marked with: opening a result scrolls there.
    public var id: String
    public var label: String
    public var page: Page
    /// Other words people look for it by.
    public var words: String

    init(_ id: String, _ page: Page, _ label: String, _ words: String) {
        self.id = id; self.page = page; self.label = label; self.words = words
    }
}

/// Every setting a person can search for. The settings screens and the main
/// search both read this one list. Each id is marked on its page with
/// `.setting(_:)` in the app.
public enum SettingsIndex {
    public static let all: [Setting] = everywhere + phone

    #if os(iOS)
    private static let phone: [Setting] = [Setting("appearance.lock", .appearance, "App lock", "face id touch id passcode pin biometric privacy security")]
    #else
    private static let phone: [Setting] = []
    #endif

    private static let everywhere: [Setting] = [
        Setting("accounts.add", .accounts, "Add an account", "mt5 broker login paper demo real new connect"),
        Setting("accounts.list", .accounts, "Switch account", "accounts change paper mt5 use remove"),
        Setting("accounts.arm", .accounts, "Arm or disarm", "trading on off automatic safety"),
        Setting("profile.signin", .profile, "Sign in or out", "log out leave brand account email"),
        Setting("profile.password", .profile, "Password", "change forgot reset new"),
        Setting("profile.twostep", .profile, "Two-step sign-in", "security 2fa two factor authenticator app email code recovery codes"),
        Setting("profile.contact", .profile, "Your details", "name whatsapp telegram link phone contact"),
        Setting("profile.tokens", .profile, "Access tokens", "mcp assistant ai api key claude"),
        Setting("profile.computers", .profile, "Your computers", "pair paired ai claude code codex ollama"),
        Setting("profile.data", .profile, "Your data", "download export delete my account privacy gdpr share anonymous totals stats consent"),
        Setting("profile.address", .profile, "Brand server", "address hub url company"),
        Setting("notifications.news", .notifications, "News release alerts", "calendar economic push notify"),
        Setting("notifications.importance", .notifications, "Which releases", "high medium importance"),
        Setting("chart.bar", .chartSettings, "Buy and Sell bar", "buttons top bottom hidden on the chart"),
        Setting("chart.oneclick", .chartSettings, "1-click trading", "one click ask confirm orders fast"),
        Setting("chart.count", .chartSettings, "Charts on screen", "two three four split layout"),
        Setting("chart.show", .chartSettings, "Show on the chart", "grid crosshair bid ask lines countdown orders trades hide"),
        Setting("chart.standard", .chartSettings, "Back to standard", "reset default layout"),
        Setting("appearance.theme", .appearance, "Theme", "dark light system night"),
        Setting("appearance.colours", .appearance, "Colours for profit and loss", "colour blind green red blue orange palette colors"),
        Setting("engine.health", .engine, "Health", "broker link prices delay status problem"),
        Setting("engine.desk", .engine, "Your own computer", "desk pairing token address remote"),
        Setting("engine.check", .engine, "Connection check", "diagnostics not connecting report support network vpn test"),
        Setting("engine.log", .engine, "Speed and reports", "log errors crashes slow orders latency timing"),
        Setting("about.version", .about, "Version and updates", "update build new"),
        Setting("about.risk", .about, "Risk notice", "disclaimer warning"),
        Setting("management.limits", .management, "Account limits", "risk cap daily loss stop currency exposure leverage"),
        Setting("management.checks", .management, "Strategy checks", "drift pause backtest"),
        Setting("management.breakeven", .management, "Auto breakeven", "break even stop entry lock"),
        Setting("management.trailing", .management, "Trailing stop", "trail distance step"),
        Setting("management.layering", .management, "Layering", "adds scale in pyramid pullback spacing"),
        Setting("management.profit", .management, "Close all when in profit", "target cash basket"),
        Setting("management.target", .management, "Daily target", "goal stop for today bank"),
        Setting("management.small", .management, "Small account override", "low account minimum lot size strategy"),
        Setting("guardian.limits", .guardian, "Prop firm limits", "ftmo fundednext drawdown daily loss the5ers"),
        Setting("guardian.close", .guardian, "Close everything", "emergency flatten panic"),
        Setting("channels.modes", .channels, "Off, Ask me or Auto", "channel mode signals automatic approve stop copying loss limit results trading rules layers targets hours"),
        Setting("channels.add", .channels, "Telegram and back-tested traders", "link telegram connect phone code add channel follow trader source"),
    ]

    public static func setting(_ id: String) -> Setting? { all.first { $0.id == id } }

    /// Settings and settings pages open to this person. Every typed word must
    /// be found; a name that starts with what was typed comes first.
    public static func find(_ query: String, viewer: Viewer) -> [Found] {
        let typed = AppMap.words(query)
        guard let first = typed.first else { return [] }
        let open = AppMap.places(for: viewer)
        let pages = Set(open.flatMap(\.views).map(\.page))
        var rows: [(found: Found, words: String)] = all.filter { pages.contains($0.page) }.map {
            (Found(label: $0.label, place: AppMap.label($0.page), target: .setting($0)), $0.words)
        }
        for place in open where ["settings", "rules"].contains(place.key) {
            for view in place.views { rows.append((Found(label: view.label, place: place.label, target: .page(view.page)), "\(view.line) \(view.words)")) }
        }
        func has(_ text: String) -> Bool { typed.allSatisfy { text.lowercased().contains($0) } }
        func rank(_ f: Found) -> Int { f.label.lowercased().hasPrefix(first) ? 0 : has(f.label) ? 1 : 2 }
        let hits = rows.filter { has("\($0.found.label) \($0.found.place) \($0.words)") }.map(\.found)
        return (0...2).flatMap { r in hits.filter { rank($0) == r } }
    }

    public static func nothing(_ query: String) -> String {
        "No setting found for \u{201C}\(query.trimmingCharacters(in: .whitespaces))\u{201D}. Try a word such as password, theme or breakeven."
    }
}
