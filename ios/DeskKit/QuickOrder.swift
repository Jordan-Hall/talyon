import Foundation

/// What Buy and Sell send on one market: the size, and a stop and target when
/// the trader has set them up. Nothing is added until they turn it on and type
/// a distance themselves.
public struct QuickOrder: Codable, Equatable {
    public enum Size: String, Codable, CaseIterable {
        case lots, percent, cash
        public var label: String {
            switch self {
            case .lots: return "Lots"
            case .percent: return "Percent of equity"
            case .cash: return "Cash at risk"
            }
        }
    }
    public var size = Size.lots
    public var percent: Double?
    public var cash: Double?
    /// Whether the distances below are added to each order.
    public var protect = false
    /// The distances are pips; else they are price.
    public var inPips = true
    public var stop: Double?
    public var target: Double?
    public init() {}

    public var unit: String { inPips ? "pips" : "price" }

    /// What is still missing before it can be saved, or nil.
    public var problem: String? {
        if protect {
            if stop == nil && target == nil { return "Type a stop or target distance, or turn this off." }
            if let stop, !(stop.isFinite && stop > 0) { return "The stop distance must be above 0." }
            if let target, !(target.isFinite && target > 0) { return "The target distance must be above 0." }
        }
        guard size != .lots else { return nil }
        guard protect, stop != nil else { return "Sizing by risk needs a stop distance: that is what the risk is measured to." }
        if size == .percent, !((percent ?? 0) > 0 && (percent ?? 0) <= 100) { return "Type a percent from above 0 to 100." }
        if size == .cash, !((cash ?? 0) > 0 && (cash ?? 0).isFinite) { return "Type how much cash to risk." }
        return nil
    }

    /// Under the size on the bar: what the number is, and what a press adds.
    public func caption(oneClick: Bool) -> String {
        let what = oneClick ? "1-click" : size == .lots ? "lots" : size == .percent ? "risk" : "cash"
        guard protect, problem == nil else { return what }
        let adds = [stop == nil ? nil : "SL", target == nil ? nil : "TP"].compactMap { $0 }.joined(separator: "+")
        return adds.isEmpty ? what : "\(what) \(adds)"
    }

    public struct Plan: Equatable {
        public var lots, sl, tp: Double
        public init(lots: Double, sl: Double, tp: Double) { self.lots = lots; self.sl = sl; self.tp = tp }
    }
    public enum Outcome: Equatable {
        case order(Plan)
        /// Why nothing can be sent as it is set up.
        case not(String)
    }

    /// The order a press makes at this price. The engine checks it again.
    public func plan(buy: Bool, entry: Double, lots: Double, equity: Double, spec: CoreSpec) -> Outcome {
        if let problem { return .not(problem) }
        guard entry.isFinite, entry > 0 else { return .not("Waiting for a live price.") }
        let one = inPips ? spec.pipSize : 1, way: Double = buy ? 1 : -1
        var plan = Plan(lots: lots, sl: 0, tp: 0)
        if protect {
            guard one > 0 else { return .not("Waiting for the broker\u{2019}s details for this market.") }
            let least = Double(spec.stopsLevelPoints) * spec.point
            if let stop {
                plan.sl = ChartOrder.at(entry - way * stop * one, spec.digits)
                if plan.sl <= 0 { return .not("The stop distance is bigger than the price.") }
                if (entry - plan.sl) * way <= 0 || abs(entry - plan.sl) + 1e-9 < least { return .not("The stop is closer than your broker allows.") }
            }
            if let target {
                plan.tp = ChartOrder.at(entry + way * target * one, spec.digits)
                if plan.tp <= 0 { return .not("The target distance is bigger than the price.") }
                if (plan.tp - entry) * way <= 0 || abs(plan.tp - entry) + 1e-9 < least { return .not("The target is closer than your broker allows.") }
            }
        }
        guard size != .lots else { return .order(plan) }
        let budget = size == .percent ? equity * (percent ?? 0) / 100 : cash ?? 0
        switch RiskSize.lots(budget: budget, entry: entry, stop: plan.sl, spec: spec) {
        case let .success(n): plan.lots = n
        case let .failure(why): return .not(why.message)
        }
        return .order(plan)
    }
}

/// The size that loses no more than a sum of money at a stop.
public enum RiskSize {
    public static func lots(budget: Double, entry: Double, stop: Double, spec: CoreSpec) -> Result<Double, TradeProblem> {
        guard stop > 0 else { return .failure(TradeProblem("Add a stop first: the risk is measured to it.")) }
        guard budget.isFinite, budget > 0 else { return .failure(TradeProblem("Waiting for the account\u{2019}s value.")) }
        guard spec.tickSize > 0, spec.tickValue > 0, spec.volumeStep > 0 else { return .failure(TradeProblem("Waiting for the broker\u{2019}s details for this market.")) }
        let loses = abs(entry - stop) / spec.tickSize * spec.tickValue
        guard loses.isFinite, loses > 0 else { return .failure(TradeProblem("The stop is at the entry.")) }
        // Down, never up: rounding must not add risk.
        guard budget / loses <= spec.volumeMax + 1e-9 else {
            return .failure(TradeProblem("That risk works out at \(Format.volume(ChartOrder.at(budget / loses, 2))) lots. The most you can enter is \(Format.volume(spec.volumeMax)) lots."))
        }
        let steps = (budget / loses / spec.volumeStep + 1e-9).rounded(.down)
        let lots = ChartOrder.at(steps * spec.volumeStep, 8)
        guard lots + 1e-9 >= spec.volumeMin else {
            return .failure(TradeProblem("That risk is less than your broker\u{2019}s smallest size, \(Format.volume(spec.volumeMin)) lots, would lose at this stop."))
        }
        return .success(lots)
    }
}

/// One of the engine's saved ways to size an order.
public struct TradePreset: Equatable, Identifiable {
    public var id: String
    public var name: String
    public var mode: String
    public var value: Double
    /// The target, in times the stop's distance.
    public var ratio: Double

    public static func list(_ data: Data) throws -> [TradePreset] {
        Doc.docs(try RawJSON.object(data)["presets"]).compactMap { d in
            let size = Doc.obj(d["size_mode"]), id = Doc.str(d["id"])
            guard !id.isEmpty else { return nil }
            return TradePreset(id: id, name: Doc.str(d["name"]), mode: Doc.str(size["mode"]), value: Doc.num(size["value"]), ratio: Doc.num(d["default_rr"]))
        }
    }

    /// `d` at this preset's size, with its target when there is already a stop.
    /// A preset never adds a stop: one that sizes by risk asks for it.
    public func applied(to d: OrderDraft, equity: Double, balance: Double, spec: CoreSpec) -> Result<OrderDraft, TradeProblem> {
        var next = d
        switch mode {
        case "fixed_lots":
            if let why = ChartOrder.sizeProblem(value, spec) { return .failure(TradeProblem(why)) }
            next.lots = value
        case "fixed_cash", "risk_pct_equity", "risk_pct_balance":
            let budget = mode == "fixed_cash" ? value : (mode == "risk_pct_equity" ? equity : balance) * value / 100
            switch RiskSize.lots(budget: budget, entry: d.entry, stop: d.sl, spec: spec) {
            case let .success(lots): next.lots = lots
            case let .failure(why): return .failure(why)
            }
        default: return .failure(TradeProblem("This preset is from a newer version. Update the app to use it."))
        }
        if d.sl > 0, ratio > 0 { next.tp = ChartOrder.at(d.entry + (d.entry - d.sl) * ratio, spec.digits) }
        return .success(next)
    }
}

/// Turning a trade round: the engine closes it and opens the other way at the same size.
public enum FlipWords {
    public static func ask(_ trade: ManagedTrade, paper: Bool) -> String {
        "Closes your \(trade.buy ? "\u{25B2} buy" : "\u{25BC} sell") of \(Format.volume(trade.volume)) lots, then opens a \(trade.buy ? "\u{25BC} sell" : "\u{25B2} buy") of the same size. "
            + "The new trade has no stop or target, unless your own rules need one. Then it keeps your old trade\u{2019}s distance."
    }

    public static func done(buy: Bool, stop: Bool, target: Bool) -> String {
        let given = [stop ? "stop" : nil, target ? "target" : nil].compactMap { $0 }.joined(separator: " and ")
        return "Reversed to \(buy ? "\u{25B2} Buy" : "\u{25BC} Sell")." + (given.isEmpty ? "" : " Your rules need a \(given), so it has your old trade\u{2019}s distance.")
    }

    /// The engine's answer. The old trade is closed by the time there is one, so
    /// a new trade that is not in is never said as "nothing happened".
    public static func read(_ data: Data, buy: Bool) throws -> (done: Bool, words: String) {
        let d = try RawJSON.object(data), plan = Doc.obj(d["plan"])
        if Doc.isTrue(d["ok"]) { return (true, done(buy: buy, stop: Doc.num(plan["new_sl"]) > 0, target: Doc.num(plan["new_tp"]) > 0)) }
        let why = Doc.str(Doc.obj(d["result"])["error"])
        return (false, "Your trade was closed, but the other way was not opened: \(why.isEmpty ? "the broker gave no reason" : why).")
    }

    /// The engine's own reason in full.
    public static func problem(_ e: DeskError) -> String { e.detail.isEmpty ? TradeWords.problem(e) : e.detail }
    /// Codes after which something may have changed at the broker.
    public static func mayHaveClosed(_ e: DeskError) -> Bool {
        TradeWords.outcomeUnknown(e) || ["reverse_close_failed", "reverse_close_unconfirmed", "reverse_open_failed"].contains(e.error)
    }
}

extension DeskClient {
    public func flip(_ ticket: Int64) async throws -> Data {
        try await call(request("/positions/\(ticket)/flip", method: "POST", body: try RawJSON.data(["dry_run": false])))
    }
    public func tradePresets() async throws -> [TradePreset] { try TradePreset.list(try await call(request("/trade/presets"))) }
}
