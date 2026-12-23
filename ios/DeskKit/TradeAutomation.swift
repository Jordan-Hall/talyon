import Foundation

/// One open trade's own trailing stop. While it has one, the general and the
/// channel's trailing leave this trade alone.
public struct TradeTrail: Equatable {
    public enum Way: String, CaseIterable {
        case fixed = "fixed_pips", atr = "atr_multiple", candles = "candle_high_low", swings = "structure_swing", steps = "step_ratchet"
        public var label: String {
            switch self {
            case .fixed: return "A set distance"
            case .atr: return "Average candle size (ATR)"
            case .candles: return "Last candles\u{2019} high or low"
            case .swings: return "Last swing"
            case .steps: return "Steps of R"
            }
        }
        /// The two numbers of this way: key, words, usual value, least, most.
        var parts: [(key: String, label: String, usual: Double, least: Double, most: Double, whole: Bool)] {
            switch self {
            case .fixed: return []
            case .atr: return [("period", "Candles in the average", 14, 2, 200, true), ("multiplier", "Times that size", 2, 0.01, 1000, false)]
            case .candles: return [("lookback_bars", "Candles to look back", 3, 1, 50, true), ("buffer_pips", "Room beyond it, pips", 2, 0, 100_000, false)]
            case .swings: return [("pivot_len", "Candles each side of a swing", 3, 1, 20, true), ("buffer_pips", "Room beyond it, pips", 2, 0, 100_000, false)]
            case .steps: return [("step_r", "Move on every, R", 1, 0.01, 1000, false), ("lock_r", "Keep behind by, R", 0.5, 0, 1000, false)]
            }
        }
    }
    public var on = true
    public var start = 30.0
    /// Else pips.
    public var startInR = false
    public var distance = 20.0
    public var step = 5.0
    public var way = Way.fixed
    public var numbers: [String: Double] = [:]
    public init() {}

    public init(_ d: JSONDoc) {
        on = !Doc.isFalse(d["enabled"])
        let s = Doc.obj(d["start"])
        startInR = Doc.str(s["unit"]) == "r"; start = Doc.num(s["value"], 30)
        distance = Doc.num(d["distance_pips"], 20); step = Doc.num(d["step_pips"], 5)
        let m = Doc.obj(d["mode"])
        way = Way(rawValue: Doc.str(m["kind"])) ?? .fixed
        for p in way.parts { if let v = RawJSON.number(m[p.key]) { numbers[p.key] = v } }
    }

    public var fields: [(key: String, label: String, value: Double)] { way.parts.map { (key: $0.key, label: $0.label, value: numbers[$0.key] ?? $0.usual) } }

    public var problem: String? {
        guard on else { return nil }
        if start < 0 || step < 0 { return "The start and the step cannot be below 0." }
        if distance <= 0 { return "Set a distance above 0." }
        for p in way.parts {
            let v = numbers[p.key] ?? p.usual
            if v < p.least || v > p.most || (p.whole && v != v.rounded()) {
                return "\(p.label): use \(p.whole ? "a whole number" : "a number") from \(Format.volume(p.least)) to \(Format.volume(p.most))."
            }
        }
        return nil
    }

    public func body() throws -> Data {
        var mode: JSONDoc = ["kind": way.rawValue]
        for p in way.parts {
            let v = numbers[p.key] ?? p.usual
            if p.whole { mode[p.key] = Int(v) } else { mode[p.key] = v }
        }
        return try RawJSON.data(["enabled": on, "start": ["unit": startInR ? "r" : "pips", "value": start] as JSONDoc,
                                 "distance_pips": distance, "step_pips": step, "mode": mode] as [String: Any])
    }
}

/// What the engine holds for one trade's trailing.
public struct TradeTrailStatus {
    /// nil: the general and the channel's trailing apply.
    public var own: TradeTrail?
    /// The channel whose brand turned trailing off: nothing can be changed then.
    public var locked: String?
    public init(_ d: JSONDoc) {
        own = Doc.has(d, "override") ? TradeTrail(Doc.obj(d["override"])) : nil
        locked = RawJSON.text(d["locked_channel"])
    }
}

/// Watches one trade for candles that turn against it once it is in profit.
public struct ReversalGuard: Equatable {
    public static let actions: [(String, String)] = [("alert", "Tell me"), ("tighten_sl", "Move the stop behind the candle"), ("take_partial", "Close part"), ("auto_close", "Close the trade")]
    public static let timeframes = ["M5", "M15", "M30", "H1"]
    public var on = false
    public var profitR = 1.0
    public var timeframe = "M15"
    public var engulfing = true, pinBar = true, strongClose = false
    public var action = "alert"
    public var part = 0.5
    public init() {}

    public init(_ d: JSONDoc) {
        on = Doc.isTrue(d["enabled"]); profitR = Doc.num(d["min_profit_r"], 1); timeframe = Doc.has(d, "timeframe") ? Doc.str(d["timeframe"]) : "M15"
        engulfing = !Doc.isFalse(d["engulfing"]); pinBar = !Doc.isFalse(d["pin_bar"]); strongClose = Doc.isTrue(d["strong_close"])
        action = Doc.has(d, "action") ? Doc.str(d["action"]) : "alert"; part = Doc.num(d["partial_fraction"], 0.5)
    }
    public var problem: String? {
        guard on else { return nil }
        if profitR < 0 || profitR > 20 { return "Start from 0 to 20 R of profit." }
        if !engulfing && !pinBar && !strongClose { return "Choose at least one kind of candle." }
        return part < 0.1 || part > 0.9 ? "Close from 10% to 90%." : nil
    }
    public func body() throws -> Data {
        try RawJSON.data(["enabled": on, "min_profit_r": profitR, "timeframe": timeframe, "engulfing": engulfing, "pin_bar": pinBar,
                          "strong_close": strongClose, "action": action, "partial_fraction": part] as [String: Any])
    }
    /// Where a trade's rule comes from when it has none of its own.
    public static func source(_ from: String) -> String {
        switch from {
        case "trade": return "This trade has its own."
        case "strategy": return "Set by its strategy."
        case "channel": return "Set by its channel."
        default: return "Set for the whole account."
        }
    }
}

/// Prices where the engine closes part of a trade by itself.
public struct PartialPlan: Equatable {
    public struct Point: Equatable {
        public var price: Double
        public var percent: Double
        public var done: Bool
        public init(price: Double, percent: Double, done: Bool = false) { self.price = price; self.percent = percent; self.done = done }
    }
    public var points: [Point] = []
    /// Move the stop to the entry once the first part has closed.
    public var breakevenAfterFirst = false
    /// The size the percentages are of, once the engine has set it.
    public var size = 0.0
    public init() {}

    public init(_ d: JSONDoc) {
        points = Doc.docs(d["points"]).map { Point(price: Doc.num($0["price"]), percent: Doc.num($0["close_pct"], 50), done: Doc.isTrue($0["done"])) }
        breakevenAfterFirst = Doc.isTrue(d["breakeven_after_first"]); size = Doc.num(d["base_volume"])
    }
    public func body() throws -> Data {
        try RawJSON.data(["points": points.map { ["price": $0.price, "close_pct": $0.percent, "done": $0.done] as JSONDoc }, "breakeven_after_first": breakevenAfterFirst] as [String: Any])
    }

    /// Why these cannot be saved, or nil. The engine makes the same checks.
    public func problem(_ t: ManagedTrade, _ spec: CoreSpec?) -> String? {
        if !points.contains(where: { !$0.done }) { return "Add at least one price." }
        if points.count > 4 { return "Use at most four prices." }
        let way: Double = t.buy ? 1 : -1
        if points.contains(where: { $0.price <= 0 || ($0.price - t.entry) * way <= 0 }) { return "Each price must be on the profit side of the entry." }
        if points.contains(where: { $0.percent < 1 || $0.percent > 90 }) { return "Close 1% to 90% at each price." }
        if points.reduce(0, { $0 + $1.percent }) > 95 { return "Leave at least 5% of the trade running." }
        let volume = size > 0 ? size : t.volume
        guard let spec, spec.volumeMin > 0, spec.volumeStep > 0, volume > 0 else { return nil }
        let least = spec.volumeMin, words = Format.volume(least)
        if volume < 2 * least - 1e-9 { return "This trade is too small to close in parts. The broker\u{2019}s smallest size is \(words) lots." }
        var closing = 0.0
        for (i, p) in points.enumerated() {
            let lots = (volume * p.percent / 100 / spec.volumeStep).rounded() * spec.volumeStep
            if lots < least - 1e-9 { return "Price \(i + 1) closes less than the broker\u{2019}s smallest size, \(words) lots. Use a higher percentage or take it away." }
            closing += lots
        }
        return volume - closing < least - 1e-9 ? "These leave less than \(words) lots running. Use lower percentages or fewer prices." : nil
    }
}

/// How one channel or strategy has done over the last 30 days.
public struct SourceScore: Identifiable, Equatable {
    public var id: String
    public var name, symbol: String
    public var closed, wins, open: Int
    public var net: Double
    public var expectancy, factor: Double?
    public var drop: Double

    public init(_ d: JSONDoc) {
        name = [Doc.str(d["label"]), Doc.str(d["source"])].first { !$0.isEmpty } ?? "Other trades"
        symbol = Doc.str(d["symbol"]); id = "\(Doc.str(d["source"]))|\(symbol)"
        closed = Int(Doc.num(d["closed"])); wins = Int(Doc.num(d["wins"])); open = Int(Doc.num(d["open"])); net = Doc.num(d["net"])
        expectancy = RawJSON.number(d["expectancy"]); factor = RawJSON.number(d["profit_factor"]); drop = Doc.num(d["cash_drawdown"])
    }
    public func lines(_ currency: String) -> [String] {
        var out = ["\(closed) closed, \(closed > 0 ? "\(Format.number(Double(wins) * 100 / Double(closed), digits: 0))% won" : "none yet")\(open > 0 ? ", \(open) open" : "")"]
        if let expectancy { out.append("Average trade \(Format.money(expectancy, currency: currency))") }
        if let factor { out.append("Profit factor \(Format.number(factor)). Worst drop \(Format.number(abs(drop))) \(currency)") }
        return out
    }
}

extension DeskClient {
    private func doc(_ path: String, _ method: String = "GET", _ body: Data? = nil) async throws -> JSONDoc { try RawJSON.object(try await call(request(path, method: method, body: body))) }
    public func tradeTrail(_ t: Int64) async throws -> TradeTrailStatus { TradeTrailStatus(try await doc("/positions/\(t)/trailing")) }
    public func setTradeTrail(_ t: Int64, _ trail: TradeTrail) async throws -> TradeTrailStatus { TradeTrailStatus(try await doc("/positions/\(t)/trailing", "PUT", try trail.body())) }
    public func clearTradeTrail(_ t: Int64) async throws -> TradeTrailStatus { TradeTrailStatus(try await doc("/positions/\(t)/trailing", "DELETE")) }
    /// The rule in force, where it comes from, and whether it is this trade's own.
    public func reversalGuard(_ t: Int64) async throws -> (rule: ReversalGuard, from: String) { Self.guarded(try await doc("/positions/\(t)/reversal-guard")) }
    public func setReversalGuard(_ t: Int64, _ rule: ReversalGuard) async throws -> (rule: ReversalGuard, from: String) { Self.guarded(try await doc("/positions/\(t)/reversal-guard", "PUT", try rule.body())) }
    public func clearReversalGuard(_ t: Int64) async throws -> (rule: ReversalGuard, from: String) { Self.guarded(try await doc("/positions/\(t)/reversal-guard", "DELETE")) }
    private static func guarded(_ d: JSONDoc) -> (rule: ReversalGuard, from: String) { (rule: ReversalGuard(Doc.obj(d["effective"])), from: Doc.str(d["source"])) }

    /// nil when the trade has none.
    public func partialPlan(_ t: ManagedTrade) async throws -> PartialPlan? {
        let data = try await call(request(Self.partials(t)))
        return String(decoding: data, as: UTF8.self).trimmed == "null" ? nil : PartialPlan(try RawJSON.object(data))
    }
    public func setPartialPlan(_ t: ManagedTrade, _ plan: PartialPlan) async throws -> PartialPlan { PartialPlan(try await doc(Self.partials(t), "PUT", try plan.body())) }
    public func clearPartialPlan(_ t: ManagedTrade) async throws { _ = try await call(request(Self.partials(t), method: "DELETE")) }
    private static func partials(_ t: ManagedTrade) -> String { "/\(t.pending ? "orders" : "positions")/\(t.ticket)/partials" }

    public func sourceScores() async throws -> (scores: [SourceScore], coverage: String) {
        let d = try await doc("/performance?days=30")
        return (scores: Doc.docs(d["scores"]).map(SourceScore.init), coverage: Doc.str(d["coverage"]))
    }
}
