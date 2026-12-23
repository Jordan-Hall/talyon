import Foundation

// Where everything lives in the app, the same places as the web and Android:
// five tabs, and one menu for the rest. The menu and the search both read this
// list, so a page cannot be in one and lost from the other.

/// Every page of the app.
public enum Page: String, CaseIterable, Hashable, Codable {
    case home, calendar
    case signals, pastSignals, channels
    case chart, markets, alerts, orderFlow, ai
    case trades, copier
    case history, performance
    case rules, management, guardian
    case strategies
    case pine, marketplace
    case training, liveCalls, events, traders
    case settings, accounts, profile, notifications, chartSettings, appearance, engine, about
    case admin, monitor

    /// The tab a page is on; nil for one that opens from the menu.
    public var tab: MainTab? {
        switch self {
        case .home: return .home
        case .signals, .pastSignals, .channels: return .signals
        case .chart: return .chart
        case .trades: return .trades
        case .history, .performance: return .history
        default: return nil
        }
    }
}

public enum MainTab: String, CaseIterable, Hashable {
    case home, signals, chart, trades, history

    public var label: String {
        switch self {
        case .home: return "Home"
        case .signals: return "Signals"
        case .chart: return "Chart"
        case .trades: return "Trades"
        case .history: return "History"
        }
    }
}

public struct PlaceView: Equatable, Identifiable {
    public var page: Page
    public var label: String
    /// What it is for, in a few words.
    public var line: String
    /// Other words people look for it by.
    public var words: String
    /// The brand switch that opens it; nil is always there.
    public var feature: String?
    /// Any one of these permissions opens it; empty is for everyone.
    public var powers: [String]
    public var id: Page { page }

    init(_ page: Page, _ label: String, _ line: String, _ words: String, feature: String? = nil, powers: [String] = []) {
        self.page = page; self.label = label; self.line = line; self.words = words; self.feature = feature; self.powers = powers
    }

    func isOpen(to viewer: Viewer) -> Bool {
        (feature.map { viewer.features.contains($0) } ?? true) && (powers.isEmpty || powers.contains { viewer.powers.contains($0) })
    }
}

public struct Place: Equatable, Identifiable {
    public var key: String
    public var label: String
    public var icon: String
    /// What is in it, for its row in the menu.
    public var line: String
    public var views: [PlaceView]
    public var id: String { key }
}

/// Who is looking: what the brand has switched on, and what their role may do.
public struct Viewer: Equatable {
    public var features: Set<String>
    public var powers: Set<String>
    public init(features: Set<String> = [], powers: Set<String> = []) { self.features = features; self.powers = powers }
}

/// One step into the menu: a group's own page, or a page.
public enum MenuStop: Hashable { case group(String), page(Page) }

public struct Found: Equatable, Identifiable {
    public enum Target: Equatable { case page(Page), setting(Setting), market(String) }
    public var label: String
    /// Where it is, in words.
    public var place: String
    public var target: Target
    public var id: String { "\(place) \(label)" }
}

public enum AppMap {
    public static let places: [Place] = [
        Place(key: "home", label: "Home", icon: "house", line: "Today, calendar and news", views: [
            PlaceView(.home, "Today", "Your account today", "home overview equity balance account"),
            PlaceView(.calendar, "Calendar and news", "Releases coming up", "economic releases events nfp cpi fomc"),
        ]),
        Place(key: "signals", label: "Signals", icon: "antenna.radiowaves.left.and.right", line: "Inbox, past signals and channels", views: [
            PlaceView(.signals, "Inbox", "What is waiting for you", "calls waiting approve"),
            PlaceView(.pastSignals, "Past signals", "What came in and what was done", "history withdrawn placed"),
            PlaceView(.channels, "Channel settings", "Which channels trade, and each one\u{2019}s rules", "auto ask me trading rules channels"),
        ]),
        Place(key: "chart", label: "Chart", icon: "chart.bar.xaxis", line: "Chart, markets, alerts and Ask AI", views: [
            PlaceView(.chart, "Chart", "Candles, studies and orders", "candles studies indicators volume order"),
            PlaceView(.markets, "Markets", "Prices and your watchlist", "prices watchlist quotes"),
            PlaceView(.alerts, "Price alerts", "Tell me when a price is reached", "notify alarm level"),
            PlaceView(.orderFlow, "Order flow", "Footprint, depth and delta", "footprint ladder tape depth delta heatmap bookmap", feature: "orderflow"),
            PlaceView(.ai, "Ask AI", "The AI\u{2019}s view, and answers to questions", "assistant ai trading desk question scalp scan models"),
        ]),
        Place(key: "trades", label: "Trades", icon: "list.bullet.rectangle", line: "Open trades, orders and the copier", views: [
            PlaceView(.trades, "Trades", "Open trades and waiting orders", "positions pending orders close breakeven partial"),
            PlaceView(.copier, "Trade copier", "Not copying yet: set up the rules", "copy trades accounts follower"),
        ]),
        Place(key: "history", label: "History", icon: "clock.arrow.circlepath", line: "Closed trades and your results", views: [
            PlaceView(.history, "Closed trades", "Every closed trade, and its review", "deals account history replay review"),
            PlaceView(.performance, "Performance", "Your journal and results", "journal equity win rate results"),
        ]),
        Place(key: "rules", label: "Rules and non-negotiables", icon: "checkmark.shield", line: "Your limits, breakeven and trailing", views: [
            PlaceView(.rules, "Non-negotiables", "The rules you hold yourself to", "rulebook discipline limits loss rules"),
            PlaceView(.management, "Trade management", "Breakeven, trailing, layering and limits", "breakeven trailing layering take profit protections risk"),
            PlaceView(.guardian, "Account Guardian", "Daily and total loss limits for this account", "prop firm drawdown daily loss"),
        ]),
        Place(key: "strategies", label: "Strategies", icon: "bolt", line: "Yours, ready-made, and build your own", views: [
            PlaceView(.strategies, "Strategies", "Yours, ready-made, and build your own", "strategy lab backtest builder build automatic portfolio replay ai finder library packs watched markets own words describe"),
        ]),
        Place(key: "scripts", label: "Scripts and marketplace", icon: "chevron.left.forwardslash.chevron.right", line: "Pine Studio, your scripts and others\u{2019}", views: [
            PlaceView(.pine, "Pine Studio", "Write, test and tune a script", "pine script editor write code my scripts indicators backtest"),
            PlaceView(.marketplace, "Marketplace", "Scripts shared by others", "install community indicators scripts"),
        ]),
        Place(key: "learn", label: "Learn and community", icon: "graduationcap", line: "Training, calculator and live calls", views: [
            PlaceView(.training, "Training", "Lessons, quizzes and the risk calculator", "course learn lessons drills quiz calculator position size academy"),
            PlaceView(.liveCalls, "Live calls", "Join, and see what is coming", "webinar recording zoom stream", feature: "live_calls"),
            PlaceView(.events, "Hubs and events", "Meet-ups near you", "meetup tour booking community", feature: "hubs_and_events"),
            PlaceView(.traders, "Traders", "Meet the traders", "mentors profiles educators follow", feature: "trader_profiles"),
        ]),
        Place(key: "settings", label: "Settings", icon: "gearshape", line: "Accounts, sign-in, alerts and appearance", views: [
            PlaceView(.accounts, "Accounts and arming", "Add, switch, arm or disarm", "mt5 paper broker connect log in demo real arm"),
            PlaceView(.profile, "Your sign-in", "Who you are signed in as", "profile password account sign in out brand email"),
            PlaceView(.notifications, "Notifications", "What reaches you", "news release alerts push"),
            PlaceView(.chartSettings, "Chart settings", "Buy and Sell, 1-click and what shows", "buy sell bar 1-click layout grid"),
            PlaceView(.appearance, "Appearance", "Light or dark, and colours", "theme dark light colours colour-blind"),
            PlaceView(.engine, "Engine and connection", "Health, and your own computer", "health broker link desk computer lease diagnostics"),
            PlaceView(.about, "About", "This version, updates and the risk notice", "version update risk notice"),
        ]),
        Place(key: "admin", label: "Admin", icon: "person.2.badge.gearshape", line: "Members, channels and branding", views: [
            PlaceView(.admin, "Brand admin", "Everything your role can open", "crm members users roles branding telegram audit brokers live calls events traders", powers: HubAdminSection.powers),
            PlaceView(.monitor, "Monitoring", "Which services are running, and how fast", "service health platform speed", powers: ["channels.manage", "tenants.manage", "audit.view_all"]),
        ]),
    ]

    /// The places open to this person, each with the pages open to them.
    public static func places(for viewer: Viewer) -> [Place] {
        places.compactMap { place in
            var open = place
            open.views = place.views.filter { $0.isOpen(to: viewer) }
            return open.views.isEmpty ? nil : open
        }
    }

    public static func place(_ key: String) -> Place? { places.first { $0.key == key } }

    /// The menu's rows: the groups that are only in the menu, then what else the five tabs hold.
    public static func menu(for viewer: Viewer) -> (groups: [Place], tabs: [Place]) {
        let open = places(for: viewer)
        let isTab: (Place) -> Bool = { MainTab(rawValue: $0.key) != nil }
        return (open.filter { !isTab($0) }, open.filter { isTab($0) && $0.views.count > 1 })
    }

    public static func label(_ page: Page) -> String {
        if page == .settings { return "Settings" }
        return places.flatMap(\.views).first { $0.page == page }?.label ?? page.rawValue
    }

    public static func line(_ page: Page) -> String { places.flatMap(\.views).first { $0.page == page }?.line ?? "" }

    static func words(_ query: String) -> [String] {
        query.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
    }

    /// Pages by name or by the words people use for them, then settings, then
    /// markets. Every typed word must be found.
    public static func search(_ query: String, viewer: Viewer, markets: [String]) -> [Found] {
        let typed = words(query)
        let open = places(for: viewer)
        var pages: [(found: Found, hay: String)] = []
        for place in open {
            for view in place.views {
                let found = Found(label: view.label, place: view.label == place.label ? "" : place.label, target: .page(view.page))
                pages.append((found, "\(view.label) \(place.label) \(view.line) \(view.words)".lowercased()))
            }
        }
        guard let first = typed.first else { return pages.map(\.found) }
        let hits = pages.filter { p in typed.allSatisfy { p.hay.contains($0) } }.map(\.found)
        let named = hits.filter { $0.label.lowercased().hasPrefix(first) } + hits.filter { !$0.label.lowercased().hasPrefix(first) }
        let settings = SettingsIndex.find(query, viewer: viewer).filter { s in
            if case .setting = s.target { return true } else { return false }
        }
        let symbol = typed.joined().uppercased()
        let symbols = markets.filter { $0.uppercased().contains(symbol) || marketName($0).uppercased().contains(symbol) }.prefix(8)
            .map { Found(label: $0, place: "Open on the chart", target: .market($0)) }
        let exact = symbols.first?.label.uppercased() == symbol
        return (exact ? symbols : []) + named + settings + (exact ? [] : symbols)
    }

    public static func nothing(_ query: String) -> String {
        "Nothing found for \u{201C}\(query.trimmingCharacters(in: .whitespaces))\u{201D}. Try a market such as XAUUSD, or a word such as alerts."
    }
}
