import Foundation

/// One number on the Trade management page.
public struct ManagedNumber: Identifiable, Equatable {
    public var path: String
    public var label: String
    public var most: Double?
    public var id: String { path }

    init(_ path: String, _ label: String, _ most: Double? = nil) { self.path = path; self.label = label; self.most = most }
}

/// Breakeven, trailing, layering, limits and targets for every market without
/// its own rule: edits made on the engine's settings document itself, so
/// nothing this app does not know about is lost. The same settings and words
/// as the web (web/src/trading/risk-controls.tsx).
public struct TradeManagement {
    public private(set) var settings: [String: Any]
    /// What was changed here, by path, in order.
    public private(set) var edits: [(path: String, value: Any)] = []

    public init(settings: [String: Any]) { self.settings = settings }

    public static let limits = [
        ManagedNumber("account_risk_cap_pct", "Risk cap %", 100),
        ManagedNumber("signal_daily_loss_pct", "Daily loss stop %", 100),
        ManagedNumber("currency_exposure_cap_pct", "Risk on one currency %", 100),
        ManagedNumber("account_max_leverage", "Largest total position (times equity)", 500),
    ]
    public static let breakeven = [
        ManagedNumber("default_rules.breakeven.trigger.value", "Move stop to entry after"),
        ManagedNumber("default_rules.breakeven.lock_pips", "Lock in (pips beyond entry)"),
    ]
    public static let trailing = [
        ManagedNumber("default_rules.trailing.activate_after.value", "Start trailing after"),
        ManagedNumber("default_rules.trailing.distance_pips", "Distance behind price (pips)"),
        ManagedNumber("default_rules.trailing.step_pips", "Step (pips)"),
    ]
    public static let profit = [
        ManagedNumber("close_in_profit.target_cash", "Target (money)"),
        ManagedNumber("close_in_profit.target_pct", "Target (% of equity)", 100),
    ]
    public static let target = [
        ManagedNumber("daily_target.target_pct", "Daily target %", 100),
        ManagedNumber("daily_target.reduced_risk_pct", "Risk per automatic trade after the target %", 100),
        ManagedNumber("daily_target.trail_pct", "Trail behind price (% of price)", 50),
        ManagedNumber("daily_target.step_pct", "Step (% of price)", 50),
    ]

    private static func keys(_ path: String) -> [String] { path.split(separator: ".").map(String.init) }

    public func value(_ path: String) -> Any? { RawJSON.value(settings, TradeManagement.keys(path)) }
    public func number(_ path: String) -> Double { RawJSON.number(value(path)) ?? 0 }
    public func isOn(_ path: String) -> Bool { RawJSON.bool(value(path)) ?? false }
    public func text(_ path: String, _ usual: String) -> String { RawJSON.text(value(path)) ?? usual }

    public mutating func set(_ path: String, _ value: Any) {
        settings = RawJSON.setting(settings, TradeManagement.keys(path), to: value)
        edits.removeAll { $0.path == path }
        edits.append((path, value))
    }
    public mutating func set(_ path: String, number: Double) { set(path, RawJSON.wire(number)) }

    /// The same changes over a newer copy: another device may have saved meanwhile.
    public func over(_ latest: [String: Any]) -> TradeManagement {
        var next = TradeManagement(settings: latest)
        for e in edits { next.set(e.path, e.value) }
        return next
    }

    // MARK: layering

    public static let layerPath = "default_rules.layering.mode"
    public enum LayerKind: String, CaseIterable {
        case withTrade = "with_trade", pips, levels
        public var label: String {
            switch self {
            case .withTrade: return "Add with the trade"
            case .pips: return "Evenly spaced pullbacks"
            case .levels: return "At support and resistance"
            }
        }
        public var explanation: String {
            switch self {
            case .withTrade: return "Adds only while the trade is winning, each time it moves further your way."
            case .pips: return "Adds as price comes back against the trade, averaging into it."
            case .levels: return "Adds against the move where price has turned before."
            }
        }
    }

    public var layerMode: [String: Any] {
        let mode = RawJSON.dict(value(TradeManagement.layerPath))
        return mode["mode"] is String ? mode : ["mode": "pips", "spacing_pips": 20]
    }
    public var layerKind: LayerKind { LayerKind(rawValue: RawJSON.text(layerMode["mode"]) ?? "") ?? .pips }

    public mutating func chooseLayer(_ kind: LayerKind) {
        guard kind != layerKind else { return }
        let mode: [String: Any]
        switch kind {
        case .withTrade: mode = ["mode": "with_trade", "step_r": 1, "max_adds": 2, "require_protected": true]
        case .pips: mode = ["mode": "pips", "spacing_pips": 20]
        case .levels: mode = ["mode": "levels", "min_gap_pips": 10]
        }
        set(TradeManagement.layerPath, mode)
    }
    public mutating func setLayer(_ key: String, _ value: Any) {
        var mode = layerMode
        mode[key] = value
        set(TradeManagement.layerPath, mode)
    }

    // MARK: checks

    /// What is wrong with it, in words, or nil when it can be saved.
    public var problem: String? {
        let numbers = TradeManagement.limits + TradeManagement.breakeven + TradeManagement.trailing + TradeManagement.profit + TradeManagement.target
        for n in numbers {
            guard let raw = value(n.path), !(raw is NSNull) else { continue }
            guard let v = RawJSON.number(raw), v >= 0, v <= (n.most ?? .infinity) else {
                return "\(n.label): use a number from 0" + (n.most.map { " to \(Format.volume($0))." } ?? ".")
            }
        }
        if isOn("default_rules.trailing.enabled"), number("default_rules.trailing.distance_pips") <= 0 {
            return "The trailing distance must be above zero while trailing is on."
        }
        if isOn("daily_target.enabled"), number("daily_target.target_pct") <= 0 || number("daily_target.trail_pct") <= 0 {
            return "The daily target and its trailing distance must be above zero while it is on."
        }
        return layerProblem
    }

    private var layerProblem: String? {
        let mode = layerMode, on = isOn("default_rules.layering.enabled")
        switch layerKind {
        case .withTrade:
            let step = RawJSON.number(mode["step_r"]) ?? 1, adds = RawJSON.number(mode["max_adds"]) ?? 2
            guard step > 0, step <= 20, adds == adds.rounded(), adds >= 1, adds <= 10 else {
                return "Add with the trade needs a step above 0 and at most 20R, and 1 to 10 adds."
            }
            if let lock = RawJSON.number(mode["lock_r"]), !(0...10).contains(lock) { return "Lock profit on every add: keep 0 to 10R." }
        case .pips:
            if on, (RawJSON.number(mode["spacing_pips"]) ?? 0) <= 0 { return "Evenly spaced pullbacks need a spacing above 0 pips." }
        case .levels:
            if (RawJSON.number(mode["min_gap_pips"]) ?? 0) < 0 { return "The gap between layers must be 0 pips or more." }
        }
        if on, let count = RawJSON.number(value("default_rules.layering.count")), count < 1 { return "Allow at least 1 layer while layering is on." }
        return nil
    }
}

/// The prop firm guard (`/propguard`). Its rules stay raw, so every field a
/// preset has goes back as it came.
public struct Guardian {
    public struct Preset: Identifiable {
        public var rules: [String: Any]
        public var name: String { RawJSON.bool(rules["enabled"]) == true ? RawJSON.text(rules["preset_name"]) ?? "Limits" : "Off" }
        public var id: String { name }
    }

    public var rules: [String: Any]?
    public var status: [String: Any]

    public static func parse(_ data: Data) throws -> Guardian {
        let root = try RawJSON.object(data)
        return Guardian(rules: root["rules"] as? [String: Any], status: RawJSON.dict(root["status"]))
    }
    public static func presets(_ data: Data) throws -> [Preset] {
        RawJSON.list(try RawJSON.object(data)["presets"]).compactMap { $0 as? [String: Any] }.map { Preset(rules: $0) }
    }

    public var isOn: Bool { RawJSON.bool(rules?["enabled"]) == true }
    public var name: String { isOn ? RawJSON.text(rules?["preset_name"]) ?? "Limits" : "Off" }
    public var words: String {
        guard isOn else { return "Off" }
        switch RawJSON.text(status["level"]) {
        case "clear": return "\u{2713} Within limits"
        case "caution": return "\u{25B2} Close to a limit"
        case "blocked": return "\u{25A0} New trades are blocked"
        default: return "Off"
        }
    }
    public var reasons: [String] { RawJSON.list(status["blocked_reasons"]).compactMap { $0 as? String } }
    public func number(_ key: String) -> Double { RawJSON.number(status[key]) ?? 0 }

    public var summary: String {
        func n(_ key: String) -> String { Format.volume(RawJSON.number(rules?[key]) ?? 0) }
        return "Loses at most \(n("max_daily_loss_pct"))% in a day and \(n("max_total_drawdown_pct"))% in total, and risks at most \(n("max_trade_risk_pct"))% on a trade. Check these against your firm\u{2019}s current rules."
    }
}

/// A price alert the brand keeps for a member (`/v1/me/alerts`). Kinds this
/// app cannot make, such as order flow, are still listed, paused and removed.
public struct PriceAlert: Identifiable {
    public var raw: [String: Any]
    public var id: String { RawJSON.text(raw["id"]) ?? "" }
    public var symbol: String { RawJSON.text(raw["symbol"]) ?? "" }
    public var paused: Bool { RawJSON.bool(raw["paused"]) ?? false }
    public var note: String { RawJSON.text(raw["note"]) ?? "" }

    public static func list(_ data: Data) throws -> [PriceAlert] {
        RawJSON.list(try RawJSON.object(data)["alerts"]).compactMap { $0 as? [String: Any] }
            .filter { ($0["id"] as? String)?.isEmpty == false }.map { PriceAlert(raw: $0) }
    }

    public var status: String {
        if RawJSON.bool(raw["flow_paused"]) == true, RawJSON.text(raw["status"]) == "watching" {
            return "\u{25CB} \(RawJSON.text(raw["flow_note"]) ?? "Paused: no live order flow")"
        }
        switch RawJSON.text(raw["status"]) {
        case "paused": return "\u{25CB} Paused"
        case "fired": return "\u{2713} Fired"
        case "expired": return "\u{2013} Expired"
        default: return "\u{25CF} Watching"
        }
    }

    public var words: String {
        let t = RawJSON.dict(raw["trigger"]), market = marketName(symbol)
        let level = Format.volume(RawJSON.number(t["level"]) ?? 0)
        let way = RawJSON.text(t["direction"]).map { $0 == "either" ? "" : " \($0)" } ?? ""
        switch RawJSON.text(t["type"]) {
        case "above": return "\(market) at or above \(level)"
        case "below": return "\(market) at or below \(level)"
        case "cross": return "\(market) crosses\(way) \(level)"
        case "pct_move":
            let minutes = Int(((RawJSON.number(t["window_ms"]) ?? 0) / 60_000).rounded())
            return "\(market) moves\(way) \(Format.volume(RawJSON.number(t["pct"]) ?? 0))% within \(minutes) minutes"
        default: return "\(market): order flow"
        }
    }

    /// The price to draw it at on a chart, while it is watching one.
    public var line: Double? {
        let t = RawJSON.dict(raw["trigger"])
        guard !paused, !["fired", "expired"].contains(RawJSON.text(raw["status"]) ?? ""), ["above", "below", "cross"].contains(RawJSON.text(t["type"]) ?? "") else { return nil }
        return RawJSON.number(t["level"]).flatMap { $0 > 0 ? $0 : nil }
    }

    /// The body that saves it with one thing changed: everything but what the hub sets.
    public func body(paused: Bool) throws -> Data {
        var o = raw
        for key in ["id", "status", "fired_count", "last_fired_ms", "version", "created_ms", "updated_ms", "flow_paused", "flow_note"] { o[key] = nil }
        o["id"] = id
        o["paused"] = paused
        return try RawJSON.data(o)
    }

    /// "above", "below" or "cross" at a price.
    public static func new(symbol: String, kind: String, level: Double, everyTime: Bool, note: String) throws -> Data {
        guard level > 0, level.isFinite else { throw TradeProblem("Enter the price.") }
        var trigger: [String: Any] = ["type": kind, "level": level]
        if kind == "cross" { trigger["direction"] = "either" }
        return try RawJSON.data(["symbol": symbol, "trigger": trigger, "side": "mid", "repeat": everyTime ? "every" : "once", "cooldown_ms": 60_000,
                                 "expires_ms": NSNull(), "note": note.trimmingCharacters(in: .whitespaces), "sound": "default", "paused": false] as [String: Any])
    }
}

/// `/calendar`: economic releases, and whether one is stopping new trades now.
public struct NewsCalendar {
    public struct Row: Identifiable, Equatable {
        public var event: NewsEvent
        public var forecast: String
        public var previous: String
        public var actual: String
        public var id: String { event.id }
    }
    public var rows: [Row]
    public var note: String
    /// The list is old or could not be read.
    public var problem: String?

    public static func parse(_ data: Data) throws -> NewsCalendar {
        let root = try RawJSON.object(data)
        func text(_ value: Any?) -> String {
            if let s = value as? String { return s }
            return RawJSON.number(value).map(Format.volume) ?? ""
        }
        let rows: [Row] = RawJSON.list(root["events"]).compactMap { item in
            guard let o = item as? [String: Any], let time = RawJSON.number(o["timestamp"]) else { return nil }
            let event = NewsEvent(title: text(o["name"]), currency: text(o["currency"]), importance: text(o["importance"]), time: time)
            return Row(event: event, forecast: text(o["forecast"]), previous: text(o["previous"]), actual: text(o["actual"]))
        }
        let failed = RawJSON.text(root["error"]) ?? ""
        let stale = RawJSON.bool(root["stale"]) == true
        return NewsCalendar(rows: rows.sorted { $0.event.time < $1.event.time }, note: RawJSON.text(root["note"]) ?? "",
                            problem: failed.isEmpty ? (stale ? "These releases may be out of date." : nil) : "The calendar could not be read: \(failed)")
    }
}
