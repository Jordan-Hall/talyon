import Foundation

/// Two orders sent as one plan. Nothing is made up: every price is one the
/// trader typed or drew, and a stop or target is only copied to the second
/// order when the first one has it.
public enum ManyOrders {
    public enum Kind: String, CaseIterable, Identifiable {
        case zone, pair, targets
        public var id: String { rawValue }
        public var label: String {
            switch self {
            case .zone: return "Two entries"
            case .pair: return "One cancels the other"
            case .targets: return "Two targets"
            }
        }
        public var about: String {
            switch self {
            case .zone: return "The risk you drew is shared between two entry prices. Both use the same stop."
            case .pair: return "A second order the other way. When one fills, the other is cancelled."
            case .targets: return "Half the size takes each target."
            }
        }
        public var field: String {
            switch self {
            case .zone: return "Second entry price"
            case .pair: return "Entry of the other order"
            case .targets: return "Second target"
            }
        }
    }

    /// Two sizes the broker takes that add up to `lots`, or nil when it is too small.
    public static func halves(_ lots: Double, _ spec: CoreSpec) -> (Double, Double)? {
        let first = ChartOrder.brokerLots(lots / 2, spec), second = ChartOrder.brokerLots(lots - first, spec)
        guard first >= spec.volumeMin - 1e-9, second >= spec.volumeMin - 1e-9, first <= lots, abs(first + second - lots) < 1e-6 else { return nil }
        return (first, second)
    }

    /// The order the other way, as far from its own stop and target as this one is.
    public static func opposite(_ d: OrderDraft, at price: Double, bid: Double, ask: Double, digits: Int) -> OrderDraft {
        var next = ChartOrder.new(symbol: d.symbol, buy: !d.buy, price: price, bid: bid, ask: ask, lots: d.lots, digits: digits, account: d.account)
        let up: Double = d.buy ? -1 : 1
        if d.sl > 0 { next.sl = ChartOrder.at(next.entry - up * abs(d.entry - d.sl), digits) }
        if d.tp > 0 { next.tp = ChartOrder.at(next.entry + up * abs(d.tp - d.entry), digits) }
        return next
    }

    /// `POST /trade/split-zone`: the engine shares the risk out; it places nothing.
    public static func zoneBody(_ d: OrderDraft, second: Double, risk: Double) throws -> Data {
        try RawJSON.data(["symbol": d.symbol, "side": d.buy ? "buy" : "sell", "entries": [d.entry, second], "sl": d.sl, "total_risk_cash": risk] as [String: Any])
    }
    public static func zone(_ data: Data, _ d: OrderDraft, bid: Double, ask: Double) throws -> [OrderDraft] {
        let legs = RawJSON.list(try RawJSON.object(data)["legs"]).map(RawJSON.dict).compactMap { leg -> OrderDraft? in
            guard let entry = RawJSON.number(leg["entry"]), let lots = RawJSON.number(leg["volume"]), entry > 0, lots > 0 else { return nil }
            var one = d
            one.entry = entry; one.lots = lots
            one.kind = ChartOrder.kindAt(buy: d.buy, price: entry, bid: bid, ask: ask)
            return one
        }
        guard legs.count == 2 else { throw ConnectionProblem("The engine did not split this order. Nothing was sent.") }
        return legs
    }

    /// Why this cannot be planned as it is, or nil.
    public static func problem(_ kind: Kind, _ d: OrderDraft, second: Double?, spec: CoreSpec) -> String? {
        guard let second, second > 0 else { return second == nil ? "That is not a price." : "Type the \(kind.field.lowercased())." }
        switch kind {
        case .zone:
            if d.isMarket { return "Two entries need prices. Draw the order at a price first." }
            if d.account.isPaper { return "Paper accounts cannot share risk over two entries. Place them one at a time." }
            if d.sl <= 0 { return "Two entries share out the risk, and there is none to share without a stop. Add one, or place them one at a time." }
            if (second - d.sl) * (d.buy ? 1 : -1) <= 0 { return "The second entry must be \(d.buy ? "above" : "below") the stop." }
            if second == d.entry { return "The two entries are the same." }
        case .pair:
            if d.isMarket { return "Both orders have to wait. Draw the order at a price first." }
            if d.account.isPaper { return "Paper accounts cannot link two orders." }
        case .targets:
            if d.tp <= 0 { return "Add the first target to the order first." }
            if second == d.tp { return "The two targets are the same." }
            if (second - d.entry) * (d.buy ? 1 : -1) <= 0 { return "The second target must be \(d.buy ? "above" : "below") the entry." }
            if halves(d.lots, spec) == nil { return "Too small to split: each half must be at least \(Format.volume(spec.volumeMin)) lots." }
        }
        return nil
    }
}

/// Two waiting orders where the engine cancels one when the other fills (`/orders/oco`).
public struct LinkedOrders: Identifiable, Equatable {
    public var id: String
    public var symbol: String
    public var first: Int64, second: Int64
    public var completed: Bool

    public static func list(_ data: Data) throws -> [LinkedOrders] {
        RawJSON.list(try RawJSON.object(data)["groups"]).map(RawJSON.dict).compactMap { o in
            guard let id = RawJSON.text(o["id"]), let a = (o["leg_a_ticket"] as? NSNumber)?.int64Value, let b = (o["leg_b_ticket"] as? NSNumber)?.int64Value else { return nil }
            return LinkedOrders(id: id, symbol: RawJSON.text(o["symbol"]) ?? "", first: a, second: b, completed: RawJSON.bool(o["completed"]) ?? false)
        }
    }
    public static func body(symbol: String, _ a: Int64, _ b: Int64, nowMs: Int64) throws -> Data {
        try RawJSON.data(["id": "oco-\(nowMs)", "symbol": symbol, "leg_a_ticket": a, "leg_b_ticket": b] as [String: Any])
    }
}
