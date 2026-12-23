import Foundation

// Changing an existing trade from the phone: the same request the Android
// app sends to POST /execution/trade-action (gd-core src/mobile_trades.rs).
// The engine takes the change only when the account and the trade are still
// what the owner reviewed, so the request carries both.

/// The account a change is meant for.
public struct MobileAccount: Codable, Equatable {
    public var login: Int64
    public var server: String
    public var currency: String

    public init(login: Int64, server: String, currency: String) {
        self.login = login
        self.server = server
        self.currency = currency
    }

    public init(_ state: CoreState) {
        self.init(login: state.login, server: state.server, currency: state.currency)
    }
}

/// The parts of a trade a change was reviewed against. P&L and price are not
/// in it: they move, and a moved price does not make a reviewed stop wrong.
public struct TradeVersion: Encodable, Equatable {
    public var symbol: String
    public var direction: String
    public var volume: Double
    public var entry: Double
    public var sl: Double
    public var tp: Double
    public var stopLimit: Double
    public var expiry: Int64

    enum CodingKeys: String, CodingKey {
        case symbol, direction, volume, entry, sl, tp
        case stopLimit = "stop_limit"
        case expiry
    }
}

/// A position or a pending order as the owner reviewed it, straight from `/state`.
public struct ManagedTrade: Equatable, Identifiable {
    public var ticket: Int64
    public var symbol: String
    /// "buy", "sell", "buy_limit", …
    public var direction: String
    public var volume: Double
    public var entry: Double
    public var sl: Double
    public var tp: Double
    public var pending: Bool
    public var stopLimit: Double
    public var expiry: Int64
    public var comment: String
    public var net: Double

    public init(position p: CorePosition) {
        ticket = p.ticket; symbol = p.symbol; direction = p.side; volume = p.volume; entry = p.priceOpen
        sl = p.sl; tp = p.tp; pending = false; stopLimit = 0; expiry = 0; comment = p.comment; net = p.net
    }

    public init(order o: CoreOrder) {
        ticket = o.ticket; symbol = o.symbol; direction = o.kind; volume = o.volume; entry = o.price
        sl = o.sl; tp = o.tp; pending = true; stopLimit = o.stopLimit; expiry = o.expiry; comment = o.comment; net = 0
    }

    public var id: String { "\(pending ? "order" : "position")-\(ticket)" }
    public var buy: Bool { Format.isBuy(direction) }
    /// A stop-limit or an order with an expiry is edited in MT5, so neither is lost.
    public var editablePending: Bool { !pending || (!direction.hasSuffix("stop_limit") && expiry == 0) }

    public var version: TradeVersion {
        TradeVersion(symbol: symbol, direction: direction, volume: volume, entry: entry, sl: sl, tp: tp, stopLimit: stopLimit, expiry: expiry)
    }
}

extension CoreState {
    /// The trade as the broker has it now, or nil when it is gone.
    public func findTrade(ticket: Int64, pending: Bool) -> ManagedTrade? {
        if pending { return orders.first { $0.ticket == ticket }.map { ManagedTrade(order: $0) } }
        return positions.first { $0.ticket == ticket }.map { ManagedTrade(position: $0) }
    }
}

/// The change itself.
public enum TradeOperation: Equatable, Encodable {
    /// New stop and target (0 removes one on a pending order); a pending order's entry.
    case edit(sl: Double, tp: Double, entry: Double?)
    /// The stop to entry.
    case breakeven(price: Double)
    /// Close part of a position.
    case partial(volume: Double)
    /// Close all of a position at market.
    case close
    /// Cancel a pending order.
    case cancel

    enum K: String, CodingKey { case action, sl, tp, entry, price, volume }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: K.self)
        switch self {
        case let .edit(sl, tp, entry):
            try c.encode("edit", forKey: .action)
            try c.encode(sl, forKey: .sl)
            try c.encode(tp, forKey: .tp)
            // A filled position's entry is not sent at all: the engine refuses it.
            try c.encodeIfPresent(entry, forKey: .entry)
        case let .breakeven(price):
            try c.encode("breakeven", forKey: .action)
            try c.encode(price, forKey: .price)
        case let .partial(volume):
            try c.encode("partial", forKey: .action)
            try c.encode(volume, forKey: .volume)
        case .close:
            try c.encode("close", forKey: .action)
        case .cancel:
            try c.encode("cancel", forKey: .action)
        }
    }
}

/// The body of POST /execution/trade-action. Keep it, and send the same bytes
/// again, to ask about a change whose outcome is not known: the engine
/// answers a repeated `mutation_id` with the first answer, never a second trade.
public struct TradeActionRequest: Encodable, Equatable {
    public var mutationId: String
    public var account: MobileAccount
    public var ticket: Int64
    public var expected: TradeVersion
    public var operation: TradeOperation

    enum CodingKeys: String, CodingKey {
        case mutationId = "mutation_id"
        case account, ticket, expected, operation
    }

    public init(account: MobileAccount, trade: ManagedTrade, operation: TradeOperation, mutationId: String = TradeActionRequest.newMutationId()) {
        self.mutationId = mutationId
        self.account = account
        self.ticket = trade.ticket
        self.expected = trade.version
        self.operation = operation
    }

    /// "mobile:" and a UUID, as the engine requires.
    public static func newMutationId() -> String { "mobile:" + UUID().uuidString.lowercased() }

    public func json() throws -> Data { try JSONEncoder().encode(self) }
}

/// The broker's answer to a command.
public struct BrokerResult: Decodable, Equatable {
    public var ok = false
    public var retcode: Int?
    public var order: Int64?
    public var deal: Int64?
    public var position: Int64?
    public var price: Double?
    public var error = ""

    enum K: String, CodingKey { case ok, retcode, order, deal, position, price, error }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ok = try c.decode(Bool.self, forKey: .ok)
        retcode = try c.optional(.retcode)
        order = try c.optional(.order)
        deal = try c.optional(.deal)
        position = try c.optional(.position)
        price = try c.optional(.price)
        error = try c.value(.error, "")
    }
}

/// The engine's refusals of a trade change, in the owner's words.
public enum TradeWords {
    public static func problem(_ e: DeskError) -> String {
        // Names what is still open. Nothing may stand in for it or shorten it.
        if e.isCloseIncomplete { return e.detail.isEmpty ? "Not everything was closed. Check Trades and close what is left in MT5." : e.detail }
        let text = "\(e.error) \(e.detail)"
        if e.status == 404 { return "This account needs an update before trades can be changed here. Nothing was sent." }
        if text.contains("trade_changed_refresh_and_review") { return "The trade changed at the broker. Review the new values and try again." }
        if text.contains("filled_position_keeps_stop_and_target") {
            return "An open trade keeps the stop and target it already has. Move them, or close the trade."
        }
        if text.contains("position_already_closed") { return "This position is already closed." }
        if text.contains("pending_order_missing_or_already_filled") { return "This order has filled or is gone. Refresh to see it." }
        if text.contains("account_changed_refresh_required") { return "The account changed. Refresh before trying again." }
        if e.error == "not_armed" { return "Arm your account on Accounts to change trades." }
        if e.error == "stale_state" { return "The broker's prices are too old. Wait for a fresh price and try again." }
        if e.isUnauthorized { return "Your computer refused \(DeviceWords.this). Pair it again in Settings." }
        return e.detail.isEmpty ? e.error.replacingOccurrences(of: "_", with: " ") : e.detail
    }

    /// Whether the change may have reached the broker: resend the same request, never a new one.
    public static func outcomeUnknown(_ e: DeskError) -> Bool {
        e.status >= 500 || e.error == "uncertain"
    }
}

// MARK: - the arithmetic behind a trade card

/// How far a level is in pips, what reaching it is worth, and which of the
/// channel's targets is next. A port of the Android TradeView, with its tests.
public enum TradeLevels {
    /// Signed pips from `from` to `to`, positive in the trade's favour.
    public static func pips(buy: Bool, from: Double, to: Double, pip: Double) -> Double? {
        guard pip > 0, from > 0, to > 0 else { return nil }
        return (to - from) * (buy ? 1 : -1) / pip
    }

    /// Money made (+) or lost (−) if price goes from `entry` to `level`.
    public static func cashAt(buy: Bool, entry: Double, level: Double, volume: Double, spec: CoreSpec?) -> Double? {
        guard let spec, spec.tickSize > 0, spec.tickValue > 0, entry > 0, level > 0 else { return nil }
        return (level - entry) * (buy ? 1 : -1) / spec.tickSize * spec.tickValue * volume
    }

    /// One of the channel's targets: its number (TP1 is 1) and price.
    public struct Target: Equatable {
        public var n: Int
        public var price: Double
        public init(n: Int, price: Double) { self.n = n; self.price = price }
    }

    /// The first target price has not reached yet, in the trade's direction.
    /// Worked out from price, not from the engine's progress, so it is called
    /// the next target, never "done".
    public static func nextTarget(buy: Bool, current: Double, targets: [Double]) -> Target? {
        guard current > 0 else { return nil }
        for (i, t) in targets.enumerated() where t > 0 && (buy ? t > current : t < current) {
            return Target(n: i + 1, price: t)
        }
        return nil
    }

    /// "+12.3 pips" / "−4.0 pips", or a dash.
    public static func pipText(_ p: Double?) -> String { p.map(Format.pips) ?? "—" }
}

/// What is being done with a trade that came from a signal.
public struct DeskPlan: Equatable {
    public var channel: String
    public var targets: [Double]
    public var riskFree: Bool
    /// The channel's settings, for its take-profit plan.
    public var rules: SignalChannel?

    public init(channel: String, targets: [Double] = [], riskFree: Bool = false, rules: SignalChannel? = nil) {
        self.channel = channel
        self.targets = targets
        self.riskFree = riskFree
        self.rules = rules
    }
}

/// Each open ticket's plan, from the signal baskets that hold it.
public func deskPlans(_ signals: SignalsState) -> [Int64: DeskPlan] {
    var plans: [Int64: DeskPlan] = [:]
    for b in signals.baskets {
        let plan = DeskPlan(channel: b.channel, targets: b.targets, riskFree: b.riskFree,
                            rules: signals.channels.first { $0.id == b.channelId })
        for t in b.tickets { plans[t] = plan }
    }
    return plans
}

/// Where the trade came from and what happens next, one line each
/// (docs/DESIGN.md, Position card, desk line).
public func deskLines(_ trade: ManagedTrade, plan: DeskPlan?, current: Double, pip: Double, digits: Int, paper: Bool = false) -> [String] {
    var lines: [String] = []
    guard let plan else {
        lines.append(trade.pending ? "Your order. It becomes a position when price reaches it."
                                   : paper ? "Your paper trade." : "Your trade. Breakeven and trailing follow Trade management.")
        let comment = trade.comment.trimmingCharacters(in: .whitespacesAndNewlines)
        if !comment.isEmpty && !comment.hasPrefix("mobile") { lines.append("Opened as \u{201C}\(comment)\u{201D}") }
        return lines
    }
    lines.append("From \(plan.channel)" + (plan.rules.map { " · \($0.rulesSummary)" } ?? ""))
    if !trade.pending {
        if let t = TradeLevels.nextTarget(buy: trade.buy, current: current, targets: plan.targets) {
            let away = TradeLevels.pipText(TradeLevels.pips(buy: trade.buy, from: current, to: t.price, pip: pip))
            let stepWords: String? = plan.rules?.planAt(t.n)
            let step = stepWords.map { ": \($0)" } ?? ""
            lines.append("Next target TP\(t.n) \(Format.price(t.price, digits: digits)) (\(away))\(step)")
        } else if !plan.targets.isEmpty && current > 0 {
            lines.append("Past every posted target. The rest stays open until its stop or you close it.")
        }
    }
    if plan.riskFree { lines.append("The stop is at breakeven. A jump in price or fees can still cost a little.") }
    return lines
}
