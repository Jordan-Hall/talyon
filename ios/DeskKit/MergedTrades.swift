import Foundation

/// Trades the trader merged, shown and changed as one. The broker keeps every
/// ticket apart: a change goes out as one request per ticket in the group.
public struct MergedTrade: Identifiable, Equatable {
    public var symbol: String
    public var buy: Bool
    public var trades: [ManagedTrade]

    public var id: Int64 { trades.map(\.ticket).min() ?? 0 }
    public var tickets: [Int64] { trades.map(\.ticket) }
    public var filled: [ManagedTrade] { trades.filter { !$0.pending } }
    public var lots: Double { filled.reduce(0) { $0 + $1.volume } }
    public var net: Double { filled.reduce(0) { $0 + $1.net } }
    /// The entry weighted by size, or nil when none has filled.
    public var averageEntry: Double? { lots > 0 ? filled.reduce(0) { $0 + $1.volume * $1.entry } / lots : nil }

    /// "0.3 lots in 2 trades, 1 waiting".
    public var sizeWords: String {
        let waiting = trades.count - filled.count
        return "\(Format.volume(lots)) lots in \(filled.count) trade\(filled.count == 1 ? "" : "s")" + (waiting > 0 ? ", \(waiting) waiting" : "")
    }

    /// One level when every trade has it, else that they differ: never one trade's price for all.
    public func shared(_ pick: (ManagedTrade) -> Double, digits: Int) -> String {
        let all = trades.map(pick)
        guard let first = all.first, all.allSatisfy({ $0 == first }) else { return "Differ" }
        return first > 0 ? Format.price(first, digits: digits) : "None"
    }

    /// Only the tickets merged, as they are open now: a later trade on the same market is not pulled in.
    public static func list(_ state: CoreState) -> [MergedTrade] {
        let open = every(state)
        return state.tradeGroups.compactMap { tickets in
            let found = tickets.compactMap { n in open.first { $0.ticket == n } }
            guard let first = found.first else { return nil }
            let trades = found.filter { $0.symbol == first.symbol && $0.buy == first.buy }
            return trades.count < 2 ? nil : MergedTrade(symbol: first.symbol, buy: first.buy, trades: trades)
        }
    }

    public static func every(_ state: CoreState) -> [ManagedTrade] {
        state.positions.map { ManagedTrade(position: $0) } + state.orders.map { ManagedTrade(order: $0) }
    }

    /// Why these cannot be one trade, or nil when they can.
    public static func problem(_ trades: [ManagedTrade]) -> String? {
        guard let first = trades.first, trades.count > 1 else { return "Choose at least two trades." }
        if trades.contains(where: { $0.symbol != first.symbol }) { return "Choose trades on one market." }
        if trades.contains(where: { $0.buy != first.buy }) { return "Choose all buys or all sells." }
        return nil
    }

    /// Whether any two of these could be merged.
    public static func possible(_ trades: [ManagedTrade]) -> Bool {
        trades.contains { a in trades.contains { b in b.ticket != a.ticket && b.symbol == a.symbol && b.buy == a.buy } }
    }

    /// The tickets to merge: a trade already merged brings the rest of its group.
    public static func tickets(_ picked: [ManagedTrade], groups: [MergedTrade]) -> [Int64] {
        var out: [Int64] = []
        for t in picked {
            let with = groups.first { $0.tickets.contains(t.ticket) }?.tickets ?? [t.ticket]
            for n in with where !out.contains(n) { out.append(n) }
        }
        return out
    }
}

/// What to do to every trade in a group.
public enum GroupAction: Equatable {
    case close
    case breakeven
    case half
    /// nil leaves that level as each trade has it.
    case levels(stop: Double?, target: Double?)

    /// The change for one trade, or nil when it is not possible there.
    public func operation(_ t: ManagedTrade, spec: CoreSpec?) -> TradeOperation? {
        switch self {
        case .close: return t.pending ? .cancel : .close
        case .breakeven: return t.pending ? nil : .breakeven(price: t.entry)
        case .half:
            guard !t.pending, let spec, let volume = GroupAction.part(t.volume, percent: 50, min: spec.volumeMin, step: spec.volumeStep) else { return nil }
            return .partial(volume: volume)
        case let .levels(stop, target):
            guard t.editablePending, stop != nil || target != nil else { return nil }
            return .edit(sl: stop ?? t.sl, tp: target ?? t.tp, entry: t.pending ? t.entry : nil)
        }
    }

    public func reach(_ trades: [ManagedTrade], spec: CoreSpec?) -> Int { trades.filter { operation($0, spec: spec) != nil }.count }

    public func words(_ n: Int) -> String {
        let trades = "\(n) trade\(n == 1 ? "" : "s")"
        switch self {
        case .close: return "Close \(trades)"
        case .breakeven: return "Move \(n) stop\(n == 1 ? "" : "s") to breakeven"
        case .half: return "Close half of \(trades)"
        case .levels: return "Save on \(trades)"
        }
    }

    /// The lots `percent` closes, on the broker's step, or nil when the trade is too small to split.
    public static func part(_ volume: Double, percent: Double, min: Double, step: Double) -> Double? {
        guard step > 0, volume.isFinite else { return nil }
        let digits = Swift.min(8, Swift.max(0, Int((-log10(step)).rounded(.up))))
        let scale = pow(10, Double(digits))
        let cut = ((volume * percent / 100 / step + 1e-9).rounded(.down) * step * scale).rounded() / scale
        return cut > 0 && cut >= min - 1e-9 && volume - cut >= min - 1e-9 ? cut : nil
    }
}

/// How a change to a group went. A lost answer stops it, since sending more
/// without knowing is how a trade is changed twice.
public struct GroupResult: Equatable {
    public var done = 0
    public var skipped = 0
    public var refused: [String] = []
    public var unsure: Int64?
    public init() {}

    public func words(of total: Int) -> String {
        var out = ["\(done) of \(total) confirmed by the broker."]
        if skipped > 0 { out.append("\(skipped) left unchanged (not possible there).") }
        if !refused.isEmpty { out.append("Refused: \(refused.joined(separator: "; ")).") }
        if let unsure { out.append("Trade \(unsure) is not confirmed yet, so the rest were not sent. Check your trades before trying again.") }
        return out.joined(separator: " ")
    }
}

/// Cancels a waiting order by itself, before it fills.
public struct OrderGuard: Equatable {
    public var ticket: Int64
    /// The order is cancelled when the price reaches this first.
    public var price: Double?
    public var untilMs: Int64?

    public static func list(_ data: Data) throws -> [OrderGuard] {
        Doc.docs(try RawJSON.object(data)["guards"]).compactMap { d in
            guard let n = RawJSON.number(d["order_ticket"]) else { return nil }
            return OrderGuard(ticket: Int64(n), price: RawJSON.number(d["invalidate_at"]), untilMs: RawJSON.number(d["expire_at_ms"]).map { Int64($0) })
        }
    }

    public static func body(_ order: ManagedTrade, price: Double?, untilMs: Int64?) throws -> Data {
        var d: JSONDoc = ["order_ticket": order.ticket, "symbol": order.symbol, "side": order.buy ? "buy" : "sell", "entry_price": order.entry]
        if let price { d["invalidate_at"] = price }
        if let untilMs { d["expire_at_ms"] = untilMs }
        return try RawJSON.data(d)
    }

    /// Why this price would not work, or nil. The engine cancels a buy once the
    /// price is at or above it and a sell once it is at or below, so a price
    /// already reached would cancel the order at once.
    public static func problem(_ order: ManagedTrade, price: Double?, untilMs: Int64?, nowMs: Int64, bid: Double?, ask: Double?) -> String? {
        if price == nil, untilMs == nil { return "Set a price, a time, or both." }
        // The engine cancels the moment the time has passed.
        if let untilMs, untilMs <= nowMs + 60_000 { return "Choose a time at least a minute from now." }
        guard let price else { return nil }
        guard price.isFinite, price > 0 else { return "Use a price above 0." }
        if order.buy, price <= order.entry { return "For a buy, use a price above its entry." }
        if !order.buy, price >= order.entry { return "For a sell, use a price below its entry." }
        if let live = order.buy ? bid : ask, order.buy ? live >= price : live <= price { return "The price is already there, so the order would be cancelled at once." }
        return nil
    }
}

extension DeskClient {
    public func mergeTrades(_ tickets: [Int64]) async throws { _ = try await call(request("/trade-groups", method: "POST", body: try RawJSON.data(["tickets": tickets]))) }
    public func splitTrades(_ tickets: [Int64]) async throws { _ = try await call(request("/trade-groups/split", method: "POST", body: try RawJSON.data(["tickets": tickets]))) }
    public func orderGuards() async throws -> [OrderGuard] { try OrderGuard.list(try await call(request("/orders/guards"))) }
    public func setOrderGuard(_ body: Data) async throws { _ = try await call(request("/orders/guards", method: "POST", body: body)) }
    public func removeOrderGuard(_ ticket: Int64) async throws { _ = try await call(request("/orders/guards/\(ticket)", method: "DELETE")) }
}
