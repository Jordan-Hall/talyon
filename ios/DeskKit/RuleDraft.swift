import Foundation

// A non-negotiable while it is being written, and the packs of ready-made
// ones: a port of web/src/trading/rule-draft.ts. The engine checks and words
// every rule; this only builds one it accepts.

public struct RuleKind: Equatable, Identifiable {
    public var key: String
    public var label: String
    public var group: String
    public var op: String
    /// What the number counts; without one the rule simply applies.
    public var unit: String?
    public var most: Double
    public var quick: [Double]
    public var event: String
    public var window: String
    /// Typed as a loss ("3" is down 3%), sent as a result below zero.
    public var loss: Bool
    /// Later steps may follow it.
    public var chain: Bool
    /// What the engine wants for a rule without a number.
    public var flag: Int

    public var id: String { key }

    init(_ key: String, _ label: String, _ group: String, _ op: String, unit: String? = nil, most: Double = 0, quick: [Double] = [],
         event: String = "entry", window: String, loss: Bool = false, chain: Bool = false, flag: Int = 1) {
        self.key = key; self.label = label; self.group = group; self.op = op; self.unit = unit; self.most = most; self.quick = quick
        self.event = event; self.window = window; self.loss = loss; self.chain = chain; self.flag = flag
    }

    public static let groups = ["Risk and size", "Trades and timing", "Results and losses", "Market conditions", "Stops", "Holding"]

    public static let all: [RuleKind] = riskKinds + timingKinds + resultKinds + marketKinds + stopKinds

    private static let account = "% of the account"
    private static let riskKinds: [RuleKind] = [
        RuleKind("risk_pct", "Most to risk on one trade", "Risk and size", "max", unit: account, most: 20, quick: [0.25, 0.5, 1, 2], window: "trade"),
        RuleKind("open_risk_pct", "Most all open trades risk together", "Risk and size", "max", unit: account, most: 100, quick: [1, 2, 3, 5], window: "now"),
        RuleKind("lots", "Largest trade size", "Risk and size", "max", unit: "lots", most: 100, quick: [0.05, 0.1, 0.5, 1], window: "trade"),
        RuleKind("reward_risk", "Least reward for the risk taken", "Risk and size", "min", unit: "times the risk", most: 10, quick: [1, 1.5, 2, 3], window: "trade"),
    ]
    private static let timingKinds: [RuleKind] = [
        RuleKind("open_trades", "Most trades open at once", "Trades and timing", "max", unit: "trades", most: 100, quick: [1, 2, 3, 5], window: "now"),
        RuleKind("open_trades_symbol", "Most trades open on one market", "Trades and timing", "max", unit: "trades", most: 100, quick: [1, 2, 3], window: "now"),
        RuleKind("trades_day", "Most trades in a day", "Trades and timing", "max", unit: "trades", most: 100, quick: [3, 5, 8, 10], window: "day"),
        RuleKind("trades_day_symbol", "Most trades in a day on one market", "Trades and timing", "max", unit: "trades", most: 100, quick: [2, 3, 5], window: "day"),
        RuleKind("minutes_since_loss", "Wait after a losing trade", "Trades and timing", "min", unit: "minutes", most: 1440, quick: [15, 30, 60, 180], window: "now"),
        RuleKind("minutes_since_loss_symbol", "Wait after a losing trade on that market", "Trades and timing", "min", unit: "minutes", most: 1440, quick: [15, 30, 60, 180], window: "now"),
        RuleKind("session_open_wait", "Wait after a session opens", "Trades and timing", "min", unit: "minutes", most: 180, quick: [15, 30, 45, 60], window: "now"),
        RuleKind("outside_hours", "Only trade on the days and hours below", "Trades and timing", "is", window: "now"),
        RuleKind("add_to_loser", "Never add to a losing trade", "Trades and timing", "is", window: "trade"),
    ]
    private static let resultKinds: [RuleKind] = [
        RuleKind("losses_day", "After this many losses in a day", "Results and losses", "max", unit: "losses", most: 100, quick: [2, 3, 4], window: "day", chain: true),
        RuleKind("loss_streak", "After this many losses in a row", "Results and losses", "max", unit: "losses", most: 100, quick: [2, 3, 4], window: "day", chain: true),
        RuleKind("win_streak", "After this many wins in a row", "Results and losses", "max", unit: "wins", most: 100, quick: [3, 5], window: "day"),
        RuleKind("day_pnl_pct", "Once the day is down by", "Results and losses", "min", unit: account, most: 100, quick: [1, 2, 3, 5], window: "day", loss: true, chain: true),
        RuleKind("week_pnl_pct", "Once the week is down by", "Results and losses", "min", unit: account, most: 100, quick: [3, 5, 8, 10], window: "week", loss: true, chain: true),
        RuleKind("drawdown_pct", "Once the account is this far below its peak", "Results and losses", "max", unit: account, most: 100, quick: [5, 8, 10], window: "peak", chain: true),
    ]
    private static let marketKinds: [RuleKind] = [
        RuleKind("spread_pips", "No entries when the spread is over", "Market conditions", "max", unit: "pips", most: 1000, quick: [3, 5, 8], window: "now"),
        RuleKind("minutes_to_news", "No entries near high-impact (red) news", "Market conditions", "min", unit: "minutes either side", most: 1440, quick: [15, 30, 60], window: "now"),
        RuleKind("minutes_to_all_news", "No entries near any scheduled news", "Market conditions", "min", unit: "minutes either side", most: 1440, quick: [10, 15, 30], window: "now"),
        RuleKind("with_trend", "Only trade with the trend on a chart", "Market conditions", "is", unit: "hour chart: 1, 4 or 24", most: 24, quick: [1, 4, 24], window: "now"),
    ]
    private static let stopKinds: [RuleKind] = [
        RuleKind("has_stop", "Every trade must carry a stop", "Stops", "is", window: "trade", flag: 0),
        RuleKind("stop_further", "Never move a stop further away", "Stops", "is", event: "stop_change", window: "trade"),
        RuleKind("stop_removed", "Never remove a stop", "Stops", "is", event: "stop_change", window: "trade"),
        RuleKind("holding_overnight", "Do not hold trades overnight", "Holding", "is", event: "holding", window: "now"),
        RuleKind("holding_weekend", "Do not hold trades over the weekend", "Holding", "is", event: "holding", window: "now"),
    ]

    public static func of(_ key: String) -> RuleKind? { all.first { $0.key == key } }
}

public enum RuleDoes: String, CaseIterable {
    case refuse, stopForDay = "stop_for_day", pauseMinutes = "pause_minutes", closeTrades = "close_trades"

    public var label: String {
        switch self {
        case .refuse: return "Refuse the order"
        case .stopForDay: return "Stop for the day"
        case .pauseMinutes: return "Pause"
        case .closeTrades: return "Close trades"
        }
    }
}

public enum RuleTrigger: String, CaseIterable {
    case losses, down, atOnce = "at_once"

    public var label: String {
        switch self {
        case .losses: return "After more losses"
        case .down: return "The day is down by"
        case .atOnce: return "Straight after"
        }
    }
}

public struct RuleStep: Equatable {
    public var on: RuleTrigger
    public var value: String
    public var does: RuleDoes
    public var minutes: String
    public var sameDay: Bool

    public init(on: RuleTrigger, value: String, does: RuleDoes, minutes: String = "30", sameDay: Bool) {
        self.on = on; self.value = value; self.does = does; self.minutes = minutes; self.sameDay = sameDay
    }
}

public struct RuleDraft {
    public var kind: String
    public var value = ""
    public var markets = ""
    /// 1 is Monday.
    public var days: [Int] = []
    public var from = ""
    public var to = ""
    /// "london", "new_york" or "fixed".
    public var zone = "london"
    /// "all", "own" or "auto".
    public var who = "all"
    public var does: RuleDoes
    public var minutes = "30"
    public var steps: [RuleStep] = []
    /// The rule being edited: what the form does not show is kept.
    public var base: [String: Any]?

    public static let mostLinks = 5
    public static let dayNames = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    public static let zones: [(value: String, label: String)] = [("london", "London"), ("new_york", "New York"), ("fixed", "UTC")]

    public init(kind: String) {
        self.kind = kind
        does = RuleDraft.doesFor(kind)[0]
        if kind == "holding_overnight" { from = "00:00"; to = "21:00" }
    }

    init(_ kind: String, value: String = "", days: [Int] = [], from: String? = nil, to: String? = nil,
         does: RuleDoes? = nil, minutes: String = "30", steps: [RuleStep] = []) {
        self.init(kind: kind)
        self.value = value; self.days = days; self.minutes = minutes; self.steps = steps
        if let from { self.from = from }
        if let to { self.to = to }
        if let does { self.does = does }
    }

    public var info: RuleKind { RuleKind.of(kind) ?? RuleKind.all[0] }

    /// What the form may do for this kind: closing trades is for ones being held.
    public static func doesFor(_ kind: String) -> [RuleDoes] {
        RuleKind.of(kind)?.event == "holding" ? [.closeTrades] : [.refuse, .stopForDay, .pauseMinutes]
    }

    /// The same rule watching something else: what still fits is kept.
    public func withKind(_ next: String) -> RuleDraft {
        var d = RuleDraft(kind: next)
        d.markets = markets; d.days = days; d.zone = zone; d.who = who; d.minutes = minutes; d.base = base
        if RuleDraft.doesFor(next).contains(does) { d.does = does }
        if RuleKind.of(next)?.chain == true { d.steps = steps }
        if next != "holding_overnight" { d.from = from; d.to = to }
        return d
    }

    /// What may set off the step after one that does `above`: after stopping for the day only closing is left.
    public static func triggersAfter(_ above: RuleDoes) -> [RuleTrigger] {
        switch above {
        case .closeTrades: return []
        case .stopForDay: return [.atOnce]
        default: return [.losses, .down, .atOnce]
        }
    }

    public static func doesAfter(_ above: RuleDoes, _ on: RuleTrigger) -> [RuleDoes] {
        on == .atOnce || above == .stopForDay ? [.closeTrades] : [.pauseMinutes, .stopForDay, .closeTrades]
    }

    public func above(_ i: Int) -> RuleDoes { i == 0 ? does : steps[i - 1].does }

    public var canAddStep: Bool {
        info.chain && steps.count + 1 < RuleDraft.mostLinks && !RuleDraft.triggersAfter(above(steps.count)).isEmpty
    }

    public var nextStep: RuleStep {
        let before = above(steps.count)
        let on = RuleDraft.triggersAfter(before).first ?? .atOnce
        let can = RuleDraft.doesAfter(before, on)
        return RuleStep(on: on, value: "1", does: can.contains(.stopForDay) ? .stopForDay : can[0], sameDay: true)
    }

    // MARK: reading what was typed

    static func number(_ text: String) -> Double? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: ",", with: ".")
        guard let last = t.last, last.isASCII, last.isNumber, t.filter({ $0 == "." }).count <= 1,
              t.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == ".") }) else { return nil }
        return Double(t.hasPrefix(".") ? "0" + t : t)
    }

    private static func whole(_ text: String, _ most: Double) -> Bool {
        guard let n = number(text) else { return false }
        return n == n.rounded() && n >= 1 && n <= most
    }

    static func minutesOf(_ clock: String) -> Int? {
        let parts = clock.trimmingCharacters(in: .whitespaces).split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 2, (1...2).contains(parts[0].count), parts[1].count == 2,
              let h = Int(parts[0]), let m = Int(parts[1]), (0..<24).contains(h), (0..<60).contains(m) else { return nil }
        return h * 60 + m
    }

    static func clockOf(_ minutes: Int) -> String { String(format: "%02d:%02d", minutes / 60, minutes % 60) }

    static func marketsOf(_ text: String) -> [String] {
        text.split(whereSeparator: { $0.isWhitespace || $0 == "," || $0 == ";" }).map { $0.uppercased() }
    }

    /// What is missing or wrong, in words; nil once it can be saved.
    public var problem: String? { valueProblem ?? whenProblem ?? stepProblem }

    private var valueProblem: String? {
        guard info.unit != nil else { return nil }
        guard let v = RuleDraft.number(value), v > 0 else { return "Type a number above 0." }
        if v < (kind == "session_open_wait" ? 1 : 0) || v > info.most { return "Type a number up to \(Format.volume(info.most))." }
        if kind == "with_trend" && ![1, 4, 24].contains(v) { return "The trend chart must be 1, 4 or 24 hours." }
        return nil
    }

    private var whenProblem: String? {
        if RuleDraft.marketsOf(markets).count > 10 { return "A rule can name at most 10 markets." }
        let hours = !from.isEmpty || !to.isEmpty
        if hours {
            guard let a = RuleDraft.minutesOf(from), let b = RuleDraft.minutesOf(to) else { return "Set both a from and a to time." }
            if a == b { return "The hours must start and end at different times." }
        }
        if kind == "outside_hours" && days.isEmpty && !hours { return "Pick the days or the hours you may trade." }
        if kind == "holding_overnight" && !hours { return "Set the hours trades may be held, such as 00:00 to 21:00." }
        if does == .pauseMinutes && !RuleDraft.whole(minutes, 1440) { return "A pause is 1 to 1,440 minutes." }
        return nil
    }

    private var stepProblem: String? {
        var deepest = kind == "day_pnl_pct" ? RuleDraft.number(value) : nil
        for (i, s) in steps.enumerated() {
            let n = "Step \(i + 2): ", before = above(i)
            if !RuleDraft.triggersAfter(before).contains(s.on) || !RuleDraft.doesAfter(before, s.on).contains(s.does) {
                return n + "this cannot come after the step above."
            }
            if s.on == .losses && !RuleDraft.whole(s.value, 10) { return n + "type how many more losses, from 1 to 10." }
            if s.on == .down {
                guard let v = RuleDraft.number(s.value), v > 0, v <= 100 else { return n + "type how far down the day is, in %." }
                if let deep = deepest, v <= deep {
                    return n + "the day must be down more than \(Format.volume(deep))% for this step to happen."
                }
                deepest = v
            }
            if s.does == .pauseMinutes && !RuleDraft.whole(s.minutes, 1440) { return n + "a pause is 1 to 1,440 minutes." }
        }
        return nil
    }

    // MARK: to and from the engine's rule

    private static func action(_ does: RuleDoes, _ minutes: String) -> Any {
        guard does == .pauseMinutes else { return does.rawValue }
        return ["pause_minutes": RawJSON.wire(number(minutes) ?? 0)]
    }

    /// The rule as the engine takes it. Only for a draft with no problem.
    public var rule: [String: Any] {
        let k = info
        let typed = k.unit != nil ? (RuleDraft.number(value) ?? 0) : Double(k.flag)
        let oldLimit = RawJSON.dict(base?["limit"])
        var out = base ?? [:]
        out["then"] = nil
        out["when"] = whenPart
        let window: Any = RawJSON.text(oldLimit["metric"]) == k.key ? (oldLimit["window"] ?? k.window) : k.window
        out["limit"] = ["metric": k.key, "op": k.op, "value": RawJSON.wire(k.loss ? -typed : typed), "window": window] as [String: Any]
        out["action"] = RuleDraft.action(does, minutes)
        if !steps.isEmpty { out["then"] = steps.map(RuleDraft.stepPart) }
        return out
    }

    private var whenPart: [String: Any] {
        var when: [String: Any] = ["event": info.event, "who": who, "symbols": RuleDraft.marketsOf(markets), "days": days.sorted()]
        if !from.isEmpty {
            let oldHours = RawJSON.dict(RawJSON.dict(base?["when"])["hours"])
            let offset: Any = zone == "fixed" ? (oldHours["utc_offset_min"] ?? 0) : zone == "london" ? 0 : -300
            when["hours"] = ["from_min": RuleDraft.minutesOf(from) ?? 0, "to_min": RuleDraft.minutesOf(to) ?? 0,
                             "zone": zone, "utc_offset_min": offset] as [String: Any]
        }
        return when
    }

    private static func stepPart(_ s: RuleStep) -> [String: Any] {
        var out: [String: Any] = ["same_day": s.on == .losses && s.sameDay, "action": action(s.does, s.minutes)]
        let v = number(s.value) ?? 0
        if s.on == .losses { out["after"] = ["metric": "losses_day", "op": "max", "value": RawJSON.wire(v), "window": "day"] as [String: Any] }
        if s.on == .down { out["after"] = ["metric": "day_pnl_pct", "op": "min", "value": RawJSON.wire(-v), "window": "day"] as [String: Any] }
        return out
    }

    private static func doesOf(_ value: Any?) -> (does: RuleDoes, minutes: String)? {
        if let pause = RawJSON.number(RawJSON.dict(value)["pause_minutes"]) { return (.pauseMinutes, Format.volume(pause)) }
        guard let word = value as? String, let does = RuleDoes(rawValue: word), does != .pauseMinutes else { return nil }
        return (does, "30")
    }

    /// The form for a saved rule; nil for one it could not show in full, so nothing is lost by saving.
    public static func from(rule: [String: Any]) -> RuleDraft? {
        let limit = RawJSON.dict(rule["limit"]), when = RawJSON.dict(rule["when"])
        guard let k = RuleKind.of(RawJSON.text(limit["metric"]) ?? ""), let does = doesOf(rule["action"]),
              let value = RawJSON.number(limit["value"]) else { return nil }
        var d = RuleDraft(kind: k.key)
        for raw in RawJSON.list(rule["then"]) {
            guard let step = stepFrom(RawJSON.dict(raw)) else { return nil }
            d.steps.append(step)
        }
        d.from = ""; d.to = ""
        if let hours = when["hours"] as? [String: Any] {
            // Hours on a clock the form cannot name would be changed by saving it.
            let zone = hours["zone"] == nil ? "fixed" : (RawJSON.text(hours["zone"]) ?? "")
            guard zones.contains(where: { $0.value == zone }) else { return nil }
            d.zone = zone
            d.from = clockOf(Int(RawJSON.number(hours["from_min"]) ?? 0))
            d.to = clockOf(Int(RawJSON.number(hours["to_min"]) ?? 0))
        }
        d.value = k.unit != nil ? Format.volume(abs(value)) : ""
        d.markets = RawJSON.list(when["symbols"]).compactMap { $0 as? String }.joined(separator: ", ")
        d.days = RawJSON.list(when["days"]).compactMap { RawJSON.number($0).map { Int($0) } }
        let who = RawJSON.text(when["who"]) ?? "all"
        d.who = ["own", "auto"].contains(who) ? who : "all"
        d.does = does.does; d.minutes = does.minutes
        d.base = rule
        return d
    }

    private static func stepFrom(_ s: [String: Any]) -> RuleStep? {
        guard let what = doesOf(s["action"]) else { return nil }
        let sameDay = RawJSON.bool(s["same_day"]) == true
        guard let after = s["after"] as? [String: Any] else {
            return RuleStep(on: .atOnce, value: "", does: what.does, minutes: what.minutes, sameDay: sameDay)
        }
        let on: RuleTrigger
        switch RawJSON.text(after["metric"]) {
        case "losses_day": on = .losses
        case "day_pnl_pct": on = .down
        default: return nil
        }
        return RuleStep(on: on, value: Format.volume(abs(RawJSON.number(after["value"]) ?? 0)), does: what.does, minutes: what.minutes, sameDay: sameDay)
    }

    /// The same promise, whatever its number and age: adding it again would only show it twice.
    public static func same(_ a: [String: Any], _ b: [String: Any]) -> Bool {
        func plain(_ r: [String: Any]) -> [String: Any]? {
            guard var d = from(rule: r) else { return nil }
            d.base = nil
            return d.rule
        }
        guard let x = plain(a), let y = plain(b) else { return false }
        return RawJSON.same(x, y)
    }

    // MARK: in words, while it is written

    private static func doing(_ does: RuleDoes, _ minutes: String) -> String {
        switch does {
        case .refuse: return "the order is refused"
        case .stopForDay: return "no more trading today"
        case .closeTrades: return "trades are closed"
        case .pauseMinutes: return "pause for \(minutes.isEmpty ? "…" : minutes) minutes"
        }
    }

    private static func stepWords(_ s: RuleStep) -> String {
        let value = s.value.isEmpty ? "…" : s.value
        let on: String
        switch s.on {
        case .atOnce: on = "Straight after"
        case .down: on = "The day is down by \(value)%"
        case .losses: on = "\(value) more \(s.value == "1" ? "loss" : "losses")\(s.sameDay ? " today" : "")"
        }
        return "\(on): \(doing(s.does, s.minutes))"
    }

    private var mainWords: String {
        let typed = value.trimmingCharacters(in: .whitespaces)
        let shown = typed.isEmpty ? "…" : typed
        if kind == "with_trend" { return "Only trade with the \(shown == "24" ? "daily" : "\(shown)-hour") trend" }
        if kind == "outside_hours" { return "Only trade on set days and hours" }
        guard let unit = info.unit else { return info.label }
        return "\(info.label): \(shown)\(unit.hasPrefix("%") ? "" : " ")\(unit)"
    }

    /// One line for the rule and one for each later step. The engine's own words replace these once it is saved.
    public var words: [String] {
        var extra: [String] = []
        if !from.isEmpty && !to.isEmpty {
            let place = RuleDraft.zones.first { $0.value == zone }?.label ?? "UTC"
            extra.append("\(from) to \(to) \(place)")
        }
        if !days.isEmpty { extra.append(days.sorted().filter { (1...7).contains($0) }.map { RuleDraft.dayNames[$0 - 1] }.joined(separator: ", ")) }
        var line = mainWords
        if !extra.isEmpty { line += " (\(extra.joined(separator: "; ")))" }
        let named = RuleDraft.marketsOf(markets)
        if !named.isEmpty { line += " on \(named.joined(separator: ", "))" }
        if who == "own" { line += ", your own trades only" }
        if who == "auto" { line += ", automatic trades only" }
        return ["\(line): \(RuleDraft.doing(does, minutes))"] + steps.map(RuleDraft.stepWords)
    }
}

public struct RulePack: Identifiable {
    public var name: String
    public var about: String
    public var rules: [RuleDraft]
    public var id: String { name }

    public static let all: [RulePack] = [
        RulePack(name: "Red-folder news shield", about: "No entries for 30 minutes either side of high-impact news.",
                 rules: [RuleDraft("minutes_to_news", value: "30")]),
        RulePack(name: "All-news shield", about: "No entries for 15 minutes either side of any scheduled news.",
                 rules: [RuleDraft("minutes_to_all_news", value: "15")]),
        RulePack(name: "Skip session-open noise", about: "Wait 15 minutes after each session opens, and trade only in London and New York hours.",
                 rules: [RuleDraft("session_open_wait", value: "15"),
                         RuleDraft("outside_hours", days: [1, 2, 3, 4, 5], from: "08:00", to: "17:00")]),
        RulePack(name: "3-step loss chain", about: "2 losses in a row pauses you for an hour. One more stops the day and closes what is open.",
                 rules: [RuleDraft("loss_streak", value: "2", does: .pauseMinutes, minutes: "60",
                                   steps: [RuleStep(on: .losses, value: "1", does: .stopForDay, sameDay: true),
                                           RuleStep(on: .atOnce, value: "", does: .closeTrades, sameDay: false)])]),
        RulePack(name: "Daily drawdown ladder", about: "Down 2% pauses you for an hour. Down 3% stops the day.",
                 rules: [RuleDraft("day_pnl_pct", value: "2", does: .pauseMinutes, minutes: "60",
                                   steps: [RuleStep(on: .down, value: "3", does: .stopForDay, sameDay: false)])]),
        RulePack(name: "Core capital protection", about: "Every trade carries a stop, stops never widen, never add to a loser, 1% at most on a trade.",
                 rules: [RuleDraft("has_stop"), RuleDraft("stop_further"), RuleDraft("add_to_loser"), RuleDraft("risk_pct", value: "1")]),
        RulePack(name: "No overnight or weekend risk", about: "Trades are closed by 21:00 London, and before the weekend.",
                 rules: [RuleDraft("holding_overnight"), RuleDraft("holding_weekend", from: "00:00", to: "20:30")]),
    ]
}
