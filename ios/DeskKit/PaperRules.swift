import Foundation

// The trader's own rules on a paper account. An engine checks them for MT5;
// the hub that fills paper orders does not, so the app does, following the
// engine's rulebook.rs. A rule that cannot be read or measured refuses the
// order and says why: none is ever passed over in silence.

/// How long a rule has stopped trading for, and how far its steps have got.
public struct RuleStanding: Codable, Equatable {
    /// No new trades until then, and why.
    public var until: Int64 = 0
    public var why = ""
    /// By rule id: the day, when each step happened, and the day's losses then.
    public var steps: [String: Steps] = [:]
    public var week: Int64 = 0
    public var weekEquity: Double = 0

    public struct Steps: Codable, Equatable {
        public var day: Int64 = 0
        public var fired: Int = 0
        public var lossesAt: Int = 0
        public init(day: Int64 = 0, fired: Int = 0, lossesAt: Int = 0) { self.day = day; self.fired = fired; self.lossesAt = lossesAt }
    }
    public init() {}
}

/// Today's trades counted from the account's own list.
public struct DayCounts: Equatable {
    public var trades = 0, tradesSymbol = 0, losses = 0, lossStreak = 0, winStreak = 0
    public var lastLoss: Int64?, lastLossSymbol: Int64?

    public init(deals: [CoreDeal], open: Set<Int64>, symbol: String, nowMs: Int64) {
        let today = PaperRules.day(nowMs) * 86_400
        let byTrade = Dictionary(grouping: deals) { $0.positionId }
        var ended: [(symbol: String, money: Double, at: Int64)] = []
        for (id, rows) in byTrade {
            if let entry = rows.filter({ $0.entry == "in" }).min(by: { $0.time < $1.time }), entry.time >= today {
                trades += 1
                if entry.symbol == symbol { tradesSymbol += 1 }
            }
            // A trade part closed is not over yet.
            guard !open.contains(id), let at = rows.filter({ $0.entry != "in" }).map(\.time).max() else { continue }
            ended.append((rows[0].symbol, rows.reduce(0) { $0 + $1.net }, at))
        }
        ended.sort { $0.at < $1.at }
        for t in ended where t.at >= today {
            if t.money < 0 { losses += 1; lossStreak += 1; winStreak = 0 }
            if t.money > 0 { winStreak += 1; lossStreak = 0 }
        }
        lastLoss = ended.last { $0.money < 0 }?.at
        lastLossSymbol = ended.last { $0.money < 0 && $0.symbol == symbol }?.at
    }
}

/// A scheduled release, as the engine's calendar gives it.
public struct NewsEvent: Equatable, Identifiable {
    public var title: String
    public var currency: String
    public var importance: String
    /// Unix seconds.
    public var time: Double
    public var id: String { "\(time) \(currency) \(title)" }
    public var isHigh: Bool { importance.lowercased() == "high" }
    public init(title: String, currency: String, importance: String, time: Double) {
        self.title = title; self.currency = currency; self.importance = importance; self.time = time
    }
}

/// What the rules need from outside the paper account.
public struct RuleSources {
    /// Nil when no calendar can be read now.
    public var news: [NewsEvent]?
    /// By chart hours (1, 4 or 24): true is up, missing is unknown.
    public var trends: [Int: Bool] = [:]
    public init(news: [NewsEvent]? = nil, trends: [Int: Bool] = [:]) { self.news = news; self.trends = trends }
}

public struct PaperRules {
    static let dayMs: Int64 = 86_400_000
    static let unread = "One of your own rules is of a kind this app can\u{2019}t check on a paper account, so nothing was sent."

    let rules: [[String: Any]]
    let account: PaperAccount
    let quotes: [PaperQuote]
    let sources: RuleSources
    let nowMs: Int64
    public private(set) var standing: RuleStanding

    /// `rules`: this account's own and the MT5 account's, both.
    public init(rules: [[String: Any]], account: PaperAccount, quotes: [PaperQuote], sources: RuleSources, standing: RuleStanding, nowMs: Int64) {
        var kept: [[String: Any]] = []
        for (i, rule) in rules.enumerated() where !kept.contains(where: { RuleDraft.same($0, rule) }) {
            var named = rule
            if (RawJSON.text(rule["id"]) ?? "").isEmpty { named["id"] = "rule\(i)" }
            kept.append(named)
        }
        self.rules = kept; self.account = account; self.quotes = quotes; self.sources = sources
        self.standing = standing; self.nowMs = nowMs
    }

    static func day(_ ms: Int64) -> Int64 { ms >= 0 ? ms / dayMs : (ms - dayMs + 1) / dayMs }

    // MARK: answers

    /// Why this new order may not go, or nil. Read `standing` again afterwards and keep it.
    public mutating func entry(_ order: OrderDraft) -> String? {
        startWeek()
        if rules.isEmpty { return nil }
        guard rules.allSatisfy(PaperRules.readable) else { return PaperRules.unread }
        if nowMs < standing.until { return standing.why }
        let facts = Facts(self, order: order)
        for rule in rules where applies(rule, "entry", facts.symbol) {
            for step in PaperRules.steps(rule) {
                if let metric = PaperRules.metric(step["after"]), let why = facts.unknown[metric] { return PaperRules.unmeasured(rule, why) }
            }
        }
        if let held = advance(facts) { return held }
        for rule in rules where applies(rule, "entry", facts.symbol) && broken(rule, facts) {
            let id = RawJSON.text(rule["id"]) ?? ""
            let started = standing.steps[id].map { $0.day == PaperRules.day(nowMs) ? $0.fired : 0 } ?? 0
            // A pause that has run out does not start again at the same step.
            if !PaperRules.steps(rule).isEmpty && started > 0 && (rule["action"] as? String) != "refuse" { continue }
            let why = refusal(rule, facts)
            // Only a rule really broken holds later trades; one that could not be measured just refuses this one.
            if facts.unknown[PaperRules.metric(rule["limit"]) ?? ""] == nil { hold(rule["action"], why) }
            return why
        }
        return nil
    }

    /// Why a waiting order may not be changed like this, or nil: only the rules about the order itself.
    public func moved(_ order: OrderDraft) -> String? {
        guard rules.allSatisfy(PaperRules.readable) else { return PaperRules.unread }
        let own: Set<String> = ["has_stop", "risk_pct", "open_risk_pct", "reward_risk", "lots"]
        let facts = Facts(self, order: order)
        let rule = rules.first { own.contains(PaperRules.metric($0["limit"]) ?? "") && applies($0, "entry", order.symbol) && broken($0, facts) }
        return rule.map { refusal($0, facts) }
    }

    /// Why this trade's stop may not go to `sl`, or nil.
    public func stopChange(_ p: PaperPosition, to sl: Double) -> String? {
        guard rules.allSatisfy(PaperRules.readable) else { return PaperRules.unread }
        var facts = Facts(self, order: nil)
        facts.symbol = p.symbol
        facts.values["stop_removed"] = p.sl > 0 && sl <= 0 ? 1 : 0
        let further = p.sl > 0 && sl > 0 && (p.isBuy ? sl < p.sl - 1e-9 : sl > p.sl + 1e-9)
        facts.values["stop_further"] = further ? 1 : 0
        return rules.first { applies($0, "stop_change", p.symbol) && broken($0, facts) }.map { refusal($0, facts) }
    }

    /// Open trades a rule about holding says to close now, and why.
    public func toClose() -> [(id: Int64, why: String)] {
        guard rules.allSatisfy(PaperRules.readable) else { return [] }
        return account.positions.compactMap { p in
            var facts = Facts(self, order: nil)
            facts.symbol = p.symbol
            let rule = rules.first { applies($0, "holding", p.symbol) && ($0["action"] as? String) == "close_trades" && broken($0, facts) }
            return rule.map { (p.id, refusal($0, facts)) }
        }
    }

    // MARK: reading a rule

    static func metric(_ part: Any?) -> String? { RawJSON.text(RawJSON.dict(part)["metric"]) }
    static func steps(_ rule: [String: Any]) -> [[String: Any]] { RawJSON.list(rule["then"]).map { RawJSON.dict($0) } }

    /// Whether every part of it is something this app knows.
    static func readable(_ rule: [String: Any]) -> Bool {
        let when = RawJSON.dict(rule["when"])
        guard RuleDraft.from(rule: rule) != nil, ["entry", "stop_change", "holding"].contains(RawJSON.text(when["event"]) ?? ""),
              ["all", "own", "auto"].contains(RawJSON.text(when["who"]) ?? "all") else { return false }
        return ["max", "min", "is"].contains(RawJSON.text(RawJSON.dict(rule["limit"])["op"]) ?? "")
    }

    private struct Clock { var day: Int; var minute: Int }

    private func local(_ hours: [String: Any]?) -> Clock {
        let zone: TimeZone
        switch RawJSON.text(hours?["zone"]) {
        case "london": zone = TimeZone(identifier: "Europe/London")!
        case "new_york": zone = TimeZone(identifier: "America/New_York")!
        default: zone = TimeZone(secondsFromGMT: Int(RawJSON.number(hours?["utc_offset_min"]) ?? 0) * 60) ?? TimeZone(secondsFromGMT: 0)!
        }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        let parts = calendar.dateComponents([.weekday, .hour, .minute], from: Date(timeIntervalSince1970: Double(nowMs) / 1000))
        // Foundation counts from Sunday; the rules from Monday.
        return Clock(day: ((parts.weekday ?? 1) + 5) % 7 + 1, minute: (parts.hour ?? 0) * 60 + (parts.minute ?? 0))
    }

    private static func holds(_ hours: [String: Any], _ minute: Int) -> Bool {
        let from = Int(RawJSON.number(hours["from_min"]) ?? 0), to = Int(RawJSON.number(hours["to_min"]) ?? 0)
        return from <= to ? minute >= from && minute < to : minute >= from || minute < to
    }

    static func covers(_ symbols: [String], _ symbol: String) -> Bool {
        func plain(_ s: String) -> String {
            let u = s.uppercased()
            if u.hasPrefix("GOLD") { return "XAUUSD" + u.dropFirst(4) }
            if u.hasPrefix("XBTUSD") { return "BTCUSD" + u.dropFirst(6) }
            return u
        }
        return symbols.isEmpty || symbols.contains { plain(symbol).hasPrefix(plain($0)) }
    }

    private func applies(_ rule: [String: Any], _ event: String, _ symbol: String) -> Bool {
        let when = RawJSON.dict(rule["when"])
        guard RawJSON.text(when["event"]) == event, RawJSON.text(when["who"]) != "auto",
              PaperRules.covers(RawJSON.list(when["symbols"]).compactMap { $0 as? String }, symbol) else { return false }
        // For these three the days and hours are the measurement itself.
        if ["outside_hours", "holding_overnight", "holding_weekend"].contains(PaperRules.metric(rule["limit"]) ?? "") { return true }
        let hours = when["hours"] as? [String: Any], days = RawJSON.list(when["days"]).compactMap { RawJSON.number($0) }
        let now = local(hours)
        if !days.isEmpty && !days.contains(Double(now.day)) { return false }
        return hours.map { PaperRules.holds($0, now.minute) } ?? true
    }

    // MARK: measuring

    private func sinceOpen(_ hours: [String: Any]?) -> Double {
        func since(_ minute: Int, _ open: Int) -> Double { Double((minute + 1440 - open) % 1440) }
        if let hours { return since(local(hours).minute, Int(RawJSON.number(hours["from_min"]) ?? 0)) }
        let london = local(["zone": "london"]).minute, york = local(["zone": "new_york"]).minute
        // Asia at midnight and London at 8, both UK; New York at 8 and US shares at 9:30, both New York.
        return min(min(since(london, 0), since(london, 480)), min(since(york, 480), since(york, 570)))
    }

    /// The number the rule is about, or nil when there is nothing to measure (no stop, no loss yet).
    private func measured(_ rule: [String: Any], _ f: Facts) -> Double? {
        let when = RawJSON.dict(rule["when"]), hours = when["hours"] as? [String: Any]
        let limit = RawJSON.dict(rule["limit"]), metric = RawJSON.text(limit["metric"]) ?? ""
        switch metric {
        case "session_open_wait": return sinceOpen(hours)
        case "with_trend":
            guard let up = sources.trends[Int(RawJSON.number(limit["value"]) ?? 0)] else { return nil }
            return up == f.buy ? 0 : 1
        case "outside_hours":
            let now = local(hours), days = RawJSON.list(when["days"]).compactMap { RawJSON.number($0) }
            let wrongDay = !days.isEmpty && !days.contains(Double(now.day))
            let wrongHour = hours.map { !PaperRules.holds($0, now.minute) } ?? false
            return wrongDay || wrongHour ? 1 : 0
        case "holding_overnight": return hours.map { PaperRules.holds($0, local($0).minute) ? 0 : 1 }
        case "holding_weekend":
            let now = local(hours)
            let friday = now.day == 5 && hours != nil && now.minute >= Int(RawJSON.number(hours?["to_min"]) ?? 0)
            return now.day >= 6 || friday ? 1 : 0
        default: return f.values[metric]
        }
    }

    private func broken(_ rule: [String: Any], _ f: Facts) -> Bool {
        let limit = RawJSON.dict(rule["limit"]), metric = RawJSON.text(limit["metric"]) ?? ""
        let value = RawJSON.number(limit["value"]) ?? 0, eps = 1e-9
        if f.unknown[metric] != nil { return true }
        guard let m = measured(rule, f) else { return metric == "with_trend" }
        switch metric {
        case "with_trend": return m >= 0.5
        case "losses_day", "loss_streak", "win_streak", "drawdown_pct": return m + eps >= value
        case "day_pnl_pct", "week_pnl_pct": return m <= value + eps
        default:
            switch RawJSON.text(limit["op"]) {
            case "max": return m > value + eps
            case "min": return m + eps < value
            default: return abs(m - value) < eps
            }
        }
    }

    // MARK: steps

    /// Moves every rule with steps on. The reason when that stopped trading.
    private mutating func advance(_ f: Facts) -> String? {
        var held: String?
        let today = PaperRules.day(nowMs)
        for rule in rules {
            let later = PaperRules.steps(rule)
            if later.isEmpty { continue }
            let id = RawJSON.text(rule["id"]) ?? ""
            var p = standing.steps[id] ?? .init(day: today)
            if p.day != today { p = .init(day: today) }
            while p.fired <= later.count && due(rule, later, p, f) {
                let link = p.fired
                p.fired += 1
                p.lossesAt = f.losses
                let action = link == 0 ? rule["action"] : later[link - 1]["action"]
                let why = link == 0 ? refusal(rule, f) : "Your rule \u{201C}\(PaperRules.describe(rule))\u{201D} has reached step \(link + 1)."
                if hold(action, why) { held = why }
            }
            standing.steps[id] = p
        }
        return held
    }

    private func due(_ rule: [String: Any], _ later: [[String: Any]], _ p: RuleStanding.Steps, _ f: Facts) -> Bool {
        if p.fired == 0 {
            return f.unknown[PaperRules.metric(rule["limit"]) ?? ""] == nil && applies(rule, "entry", f.symbol) && broken(rule, f)
        }
        let after = RawJSON.dict(later[p.fired - 1]["after"])
        guard let metric = RawJSON.text(after["metric"]) else { return true }
        let value = RawJSON.number(after["value"]) ?? 0
        if f.unknown[metric] != nil { return false }
        if metric == "day_pnl_pct" { return (f.values[metric] ?? 0) <= value + 1e-9 }
        return Double(max(0, f.losses - p.lossesAt)) + 1e-9 >= value
    }

    /// Stops new trades for a while when `action` says to. A longer stop already in force is kept.
    @discardableResult
    private mutating func hold(_ action: Any?, _ why: String) -> Bool {
        let until: Int64
        if (action as? String) == "stop_for_day" {
            until = (PaperRules.day(nowMs) + 1) * PaperRules.dayMs
        } else if let minutes = RawJSON.number(RawJSON.dict(action)["pause_minutes"]) {
            until = nowMs + Int64(minutes) * 60_000
        } else { return false }
        if standing.until < until { standing.until = until; standing.why = why }
        return true
    }

    private mutating func startWeek() {
        let day = PaperRules.day(nowMs), week = (day + 3) / 7
        guard standing.week != week, account.unpriced == 0 else { return }
        // First seen part way through the week: take off what was made since
        // Monday, when the list goes back that far. 0 means it is not known.
        let monday = (week * 7 - 3) * PaperRules.dayMs
        let made = account.recentTrades.filter { $0.closedMs >= monday }.reduce(0) { $0 + $1.pnl }
        standing.week = week
        standing.weekEquity = goesBack(to: monday) ? account.balance - made : 0
    }

    fileprivate func goesBack(to ms: Int64) -> Bool {
        account.recentTrades.count < PaperAccount.tradesKept || (account.recentTrades.map(\.closedMs).min() ?? ms) < ms
    }

    // MARK: in words

    static func describe(_ rule: [String: Any]) -> String {
        RuleDraft.from(rule: rule)?.words.joined(separator: ". Then ") ?? "One of your rules"
    }

    private static func unmeasured(_ rule: [String: Any], _ why: String) -> String {
        "Your rule \u{201C}\(describe(rule))\u{201D} can\u{2019}t be checked on this paper account, because \(why) Nothing was sent."
    }

    private func refusal(_ rule: [String: Any], _ f: Facts) -> String {
        let limit = RawJSON.dict(rule["limit"]), metric = RawJSON.text(limit["metric"]) ?? ""
        if let why = f.unknown[metric] { return PaperRules.unmeasured(rule, why) }
        let next: String
        if (rule["action"] as? String) == "stop_for_day" { next = " Trading stops until tomorrow." }
        else if let m = RawJSON.number(RawJSON.dict(rule["action"])["pause_minutes"]) { next = " No new trades for \(Format.volume(m)) min." }
        else if (rule["action"] as? String) == "close_trades" { next = " The trade is closed." }
        else { next = "" }
        let v = RawJSON.number(limit["value"]) ?? 0
        let said = PaperRules.words(metric, measured: measured(rule, f), value: v) ?? "This breaks your rule: \(PaperRules.describe(rule))."
        return said + next
    }

    private static func words(_ metric: String, measured m: Double?, value: Double) -> String? {
        let v = Format.volume(value)
        func n(_ digits: Int) -> String { Format.number(m ?? 0, digits: digits) }
        let whole = Format.volume(m ?? 0)
        switch metric {
        case "risk_pct": return "This trade risks \(n(2))% of the account; your limit is \(v)%."
        case "open_risk_pct": return "All open trades together would risk \(n(2))% of the account; your limit is \(v)%."
        case "lots": return "This trade is \(whole) lots; your limit is \(v)."
        case "open_trades", "open_trades_symbol": return "This would make \(whole) trades open\(metric == "open_trades" ? "" : " on this market"); your limit is \(v)."
        case "trades_day", "trades_day_symbol": return "This would be trade \(whole) today\(metric == "trades_day" ? "" : " on this market"); your limit is \(v)."
        case "losses_day": return "You have \(whole) losses today; your limit is \(v)."
        case "loss_streak": return "You have \(whole) losses in a row today."
        case "win_streak": return "You have \(whole) wins in a row today."
        case "day_pnl_pct": return "The day is down \(Format.number(-(m ?? 0), digits: 1))%; your limit is \(Format.volume(-value))%."
        case "week_pnl_pct": return "The week is down \(Format.number(-(m ?? 0), digits: 1))%; your limit is \(Format.volume(-value))%."
        case "drawdown_pct": return "The account is \(n(1))% below its peak; your limit is \(v)%."
        case "minutes_since_loss", "minutes_since_loss_symbol": return "Your last loss was \(n(0)) min ago; you wait \(v) min."
        case "reward_risk": return "The target is \(n(2)) times the risk; you ask for at least \(v)."
        case "has_stop": return value == 0 ? "This trade has no stop, and your own rule says every trade carries one. Add one and send it again." : nil
        case "spread_pips": return "The spread is \(n(1)) pips; your limit is \(v)."
        case "minutes_to_news": return "Big news is \(n(0)) min away; you wait \(v) min either side."
        case "minutes_to_all_news": return "Scheduled news is \(n(0)) min away; you wait \(v) min either side."
        case "session_open_wait": return "A session opened \(n(0)) min ago; you wait \(v) min after the open."
        case "with_trend":
            guard let m else { return "The trend can\u{2019}t be read for this market yet, so your rule holds this trade back." }
            return m >= 0.5 ? "This trade is against the \(value == 24 ? "daily" : "\(v)-hour") trend." : nil
        case "add_to_loser": return "This adds to a losing trade on the same market."
        case "stop_further": return "Your own rule says a stop is never moved further away."
        case "stop_removed": return "Your own rule says a stop is never taken off."
        default: return nil
        }
    }

    // MARK: facts

    /// Everything a rule can read about one moment. `unknown` is what could not
    /// be read, and why: a rule about one of these refuses.
    fileprivate struct Facts {
        var symbol = ""
        var buy = true
        var losses = 0
        var values: [String: Double] = [:]
        var unknown: [String: String] = [:]

        init(_ r: PaperRules, order: OrderDraft?) {
            symbol = order?.symbol ?? ""
            buy = order?.buy ?? true
            countDay(r)
            measureAccount(r)
            if let order { measure(order, r) }
        }

        private mutating func lost(_ why: String, _ metrics: String...) { for m in metrics { unknown[m] = why } }

        private mutating func countDay(_ r: PaperRules) {
            let a = r.account, today = PaperRules.day(r.nowMs)
            let c = DayCounts(deals: a.deals(), open: Set(a.positions.map(\.id)), symbol: symbol, nowMs: r.nowMs)
            if !r.goesBack(to: today * PaperRules.dayMs) {
                lost("this account lists only its last \(PaperAccount.tradesKept) trades and today has more.",
                     "trades_day", "trades_day_symbol", "losses_day", "loss_streak", "win_streak", "minutes_since_loss", "minutes_since_loss_symbol")
            }
            let waiting = a.orders.filter { PaperRules.day($0.createdMs) == today }
            losses = c.losses
            values["trades_day"] = Double(c.trades + waiting.count + 1)
            values["trades_day_symbol"] = Double(c.tradesSymbol + waiting.filter { $0.symbol == symbol }.count + 1)
            values["losses_day"] = Double(c.losses)
            values["loss_streak"] = Double(c.lossStreak)
            values["win_streak"] = Double(c.winStreak)
            values["minutes_since_loss"] = c.lastLoss.map { Double(r.nowMs / 1000 - $0) / 60 }
            values["minutes_since_loss_symbol"] = c.lastLossSymbol.map { Double(r.nowMs / 1000 - $0) / 60 }
        }

        private mutating func measureAccount(_ r: PaperRules) {
            let a = r.account
            func change(from: Double) -> Double { from > 0 ? (a.equity - from) / from * 100 : 0 }
            if a.unpriced > 0 { lost("an open trade has no live price right now.", "day_pnl_pct", "week_pnl_pct", "drawdown_pct", "open_risk_pct", "add_to_loser") }
            if r.standing.weekEquity <= 0 { lost("what it was worth on Monday isn\u{2019}t known.", "week_pnl_pct") }
            let peak = max(a.peakEquity, a.equity)
            values["day_pnl_pct"] = change(from: a.dayStartEquity)
            values["week_pnl_pct"] = change(from: r.standing.weekEquity)
            values["drawdown_pct"] = peak > 0 ? (peak - a.equity) / peak * 100 : 0
            values["open_trades"] = Double(a.positions.count + 1)
            values["open_trades_symbol"] = Double(a.positions.filter { $0.symbol == symbol }.count + 1)
        }

        private mutating func measure(_ o: OrderDraft, _ r: PaperRules) {
            let a = r.account, market = a.markets.first { $0.symbol == o.symbol }
            values["lots"] = o.lots
            values["has_stop"] = o.sl > 0 ? 1 : 0
            values["add_to_loser"] = a.positions.contains { $0.symbol == o.symbol && $0.isBuy == o.buy && ($0.floatingPnl ?? 0) < 0 } ? 1 : 0
            if o.entry > 0 && o.sl > 0 && o.tp > 0 && o.entry != o.sl { values["reward_risk"] = abs(o.tp - o.entry) / abs(o.entry - o.sl) }
            measureRisk(o, r, market)
            measureSpread(o, r, market)
            measureNews(o, r)
        }

        private mutating func measureRisk(_ o: OrderDraft, _ r: PaperRules, _ market: PaperMarket?) {
            let a = r.account
            if o.sl > 0 && market == nil { lost("this market can\u{2019}t be valued right now.", "risk_pct", "open_risk_pct") }
            if a.equity <= 0 { lost("the account has nothing left in it.", "risk_pct", "open_risk_pct"); return }
            var risk: Double?
            if let market, o.sl > 0 { risk = abs(o.entry - o.sl) * market.perUnit * o.lots }
            values["risk_pct"] = risk.map { $0 / a.equity * 100 }
            var held = risk ?? 0
            var open: [(symbol: String, buy: Bool, volume: Double, from: Double, sl: Double)] = []
            for p in a.positions { open.append((p.symbol, p.isBuy, p.volume, p.entryPrice, p.sl)) }
            for w in a.orders { open.append((w.symbol, w.isBuy, w.volume, w.price, w.sl)) }
            for t in open {
                // A trade with no stop can lose everything, so it counts as the whole account.
                if t.sl <= 0 { held += a.equity; continue }
                guard let m = a.markets.first(where: { $0.symbol == t.symbol }) else {
                    lost("an open trade on \(t.symbol) can\u{2019}t be valued right now.", "open_risk_pct"); continue
                }
                held += max(0, (t.buy ? t.from - t.sl : t.sl - t.from) * m.perUnit * t.volume)
            }
            values["open_risk_pct"] = held / a.equity * 100
        }

        private mutating func measureSpread(_ o: OrderDraft, _ r: PaperRules, _ market: PaperMarket?) {
            guard let q = r.quotes.first(where: { $0.symbol == o.symbol }), q.bid > 0, q.ask >= q.bid, let market else {
                lost("this market has no live price right now.", "spread_pips"); return
            }
            if q.note.lowercased().contains("no spread") { lost("the prices here come without a spread.", "spread_pips"); return }
            let tick = pow(10, -Double(market.digits))
            let pip = CoreSpec(symbol: o.symbol, digits: market.digits, point: tick, tickSize: tick, referencePrice: q.bid).pipSize
            values["spread_pips"] = pip > 0 ? (q.ask - q.bid) / pip : nil
        }

        private mutating func measureNews(_ o: OrderDraft, _ r: PaperRules) {
            guard let news = r.sources.news else {
                lost("the news calendar can\u{2019}t be read right now.", "minutes_to_news", "minutes_to_all_news"); return
            }
            let wanted = PaperRules.currencies(o.symbol)
            let mine = news.filter { wanted == nil || wanted!.contains($0.currency.uppercased()) }
            let now = Double(r.nowMs) / 1000
            values["minutes_to_all_news"] = mine.map { abs($0.time - now) / 60 }.min()
            values["minutes_to_news"] = mine.filter(\.isHigh).map { abs($0.time - now) / 60 }.min()
        }
    }

    /// The currencies whose news moves `symbol`, or nil when it isn't known and every release counts.
    static func currencies(_ symbol: String) -> Set<String>? {
        let money: Set<String> = ["USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF", "CNY"]
        let metalOrCoin: Set<String> = ["XAU", "XAG", "BTC", "ETH", "XPT", "XPD"]
        let s = String(symbol.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) })
        if s.hasPrefix("GER") || s.hasPrefix("DE40") { return ["EUR", "USD"] }
        if ["SP500", "US500", "SPX500", "NAS100", "US100", "USTEC", "US30", "GOLD"].contains(where: { s.hasPrefix($0) }) { return ["USD"] }
        guard s.count >= 6 else { return nil }
        let base = String(s.prefix(3)), quote = String(s.dropFirst(3).prefix(3))
        guard money.contains(quote) else { return nil }
        if metalOrCoin.contains(base) { return [quote] }
        return money.contains(base) ? [base, quote] : nil
    }

    /// Chart hours (1, 4 or 24) any of these rules needs the trend of.
    public static func trendsNeeded(_ rules: [[String: Any]]) -> Set<Int> {
        Set(rules.compactMap { metric($0["limit"]) == "with_trend" ? RawJSON.number(RawJSON.dict($0["limit"])["value"]).map { Int($0) } : nil })
    }

    public static func newsNeeded(_ rules: [[String: Any]]) -> Bool {
        rules.contains { ["minutes_to_news", "minutes_to_all_news"].contains(metric($0["limit"]) ?? "") }
    }

    /// Up when the 20-candle average is over the 50-candle one; nil with too few candles to say.
    public static func trendUp(_ closes: [Double]) -> Bool? {
        guard closes.count >= 60 else { return nil }
        func ema(_ n: Int) -> Double {
            var v = closes.prefix(n).reduce(0, +) / Double(n)
            let k = 2 / Double(n + 1)
            for c in closes.dropFirst(n) { v += (c - v) * k }
            return v
        }
        return ema(20) > ema(50)
    }
}

/// A paper account's own rules as the hub keeps them, and changing them the
/// way the engine changes an MT5 account's: a new rule is free to change for
/// 24 hours; after that a change or a removal waits 24 hours.
public struct PaperRulebook {
    public static let waitMs: Int64 = 24 * 3_600_000
    static let pendingKey = "rulebook_pending"

    public enum Change {
        case add([String: Any])
        case change(id: String, [String: Any])
        case remove(id: String)
        case keep(id: String)
    }

    public private(set) var version: Int64
    public private(set) var settings: [String: Any]
    public private(set) var rules: [[String: Any]]
    public private(set) var pending: [[String: Any]]

    /// `/v1/paper/accounts/{id}/config`. Unreadable is an error, never "no rules".
    public init(config data: Data, nowMs: Int64) throws {
        let problem = ConnectionProblem("This paper account\u{2019}s own rules could not be read.")
        let root = try RawJSON.object(data)
        guard let config = root["config"] else { throw problem }
        if config is NSNull {
            version = 0; settings = RawJSON.dict(root["defaults"]); rules = []; pending = []
            return
        }
        guard let c = config as? [String: Any], let v = c["version"] as? NSNumber else { throw problem }
        version = v.int64Value
        settings = RawJSON.dict(c["settings"])
        func list(_ value: Any?) throws -> [[String: Any]] {
            if value == nil || value is NSNull { return [] }
            guard let rows = value as? [[String: Any]] else { throw problem }
            return rows
        }
        rules = try list(c["rulebook"])
        pending = try list(settings[PaperRulebook.pendingKey])
        settle(nowMs)
    }

    private static func ms(_ o: [String: Any], _ key: String) -> Int64 { (o[key] as? NSNumber)?.int64Value ?? 0 }
    private func index(_ id: String) throws -> Int {
        guard let i = rules.firstIndex(where: { $0["id"] as? String == id }) else { throw TradeProblem("There is no rule with that id.") }
        return i
    }

    /// Every wait that is over, applied.
    private mutating func settle(_ now: Int64) {
        for c in pending where PaperRulebook.ms(c, "effective_ms") <= now {
            guard let id = c["id"] as? String, let i = rules.firstIndex(where: { $0["id"] as? String == id }) else { continue }
            if var to = c["to"] as? [String: Any] {
                to["id"] = id; to["since_ms"] = PaperRulebook.ms(c, "effective_ms")
                rules[i] = to
            } else { rules.remove(at: i) }
        }
        pending = pending.filter { PaperRulebook.ms($0, "effective_ms") > now }
    }

    public mutating func apply(_ change: Change, nowMs: Int64) throws {
        func free(_ i: Int) -> Bool { nowMs - PaperRulebook.ms(rules[i], "since_ms") < PaperRulebook.waitMs }
        func wait(_ id: String, _ to: Any) -> [String: Any] {
            ["id": id, "to": to, "requested_ms": nowMs, "effective_ms": nowMs + PaperRulebook.waitMs]
        }
        switch change {
        case let .add(rule):
            var named = rule
            if (rule["id"] as? String ?? "").isEmpty { named["id"] = PaperRulebook.newId() }
            guard !rules.contains(where: { $0["id"] as? String == named["id"] as? String }) else { throw TradeProblem("There is already a rule with that id.") }
            named["since_ms"] = nowMs
            rules.append(named)
        case let .change(id, rule):
            let i = try index(id)
            let isFree = free(i)
            var next = rule
            next["id"] = id
            next["since_ms"] = isFree ? PaperRulebook.ms(rules[i], "since_ms") : 0
            pending.removeAll { $0["id"] as? String == id }
            if isFree { rules[i] = next } else { pending.append(wait(id, next)) }
        case let .remove(id):
            let i = try index(id)
            let isFree = free(i)
            pending.removeAll { $0["id"] as? String == id }
            if isFree { rules.remove(at: i) } else { pending.append(wait(id, NSNull())) }
        case let .keep(id):
            pending.removeAll { $0["id"] as? String == id }
        }
    }

    private static func newId() -> String {
        let letters = UUID().uuidString.lowercased().filter { $0 != "-" }
        return "r" + String(letters.prefix(6))
    }

    /// The body for PUT: settings go back as they came, apart from what waits.
    public func body() throws -> Data {
        var kept = settings
        kept[PaperRulebook.pendingKey] = pending
        return try RawJSON.data(["base_version": version, "settings": kept, "rulebook": rules] as [String: Any])
    }

    /// The same shape the engine's `/rulebook` gives, for the one rules screen.
    public func view(nowMs: Int64) -> Rulebook {
        Rulebook(rules: rules.map {
            RuleLine(rule: $0, text: PaperRules.describe($0), freeUntilMs: PaperRulebook.ms($0, "since_ms") + PaperRulebook.waitMs)
        }, pending: pending.map { c in
            let to = c["to"] as? [String: Any]
            return RulePending(id: c["id"] as? String ?? "", effectiveMs: PaperRulebook.ms(c, "effective_ms"),
                               text: to.map { PaperRules.describe($0) }, removes: to == nil)
        }, nowMs: nowMs)
    }
}
