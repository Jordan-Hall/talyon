import Foundation

/// The account something is meant for. A drawn order carries it, so it is only
/// ever sent there: switching accounts can never move a paper order to MT5.
public enum AccountKey: Hashable, Codable {
    case mt5(login: Int64, server: String)
    case paper(id: String)

    public var isPaper: Bool { if case .paper = self { return true } else { return false } }
    public var paperId: String? { if case let .paper(id) = self { return id } else { return nil } }
    public var text: String {
        switch self {
        case let .mt5(login, server): return "mt5:\(login)@\(server)"
        case let .paper(id): return "paper:\(id)"
        }
    }
}

/// The trader's own rules that say a trade placed by hand must have a stop.
/// Nothing else asks for one. The engine checks every rule when the order is
/// sent; this only lets the app ask before that.
public enum StopRules {
    /// The rule that asks for a stop on `symbol`, in the engine's words, or nil.
    public static func forSymbol(_ book: Rulebook?, _ symbol: String) -> String? {
        guard let line = book?.rules.first(where: { asks($0.rule, symbol) }) else { return nil }
        let text = line.text.trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? "Every trade carries a stop" : text
    }

    private static func asks(_ rule: [String: Any], _ symbol: String) -> Bool {
        let when = RawJSON.dict(rule["when"]), limit = RawJSON.dict(rule["limit"])
        guard RawJSON.text(when["event"]) == "entry", RawJSON.text(when["who"]) != "auto",
              RawJSON.text(limit["metric"]) == "has_stop", RawJSON.number(limit["value"]) == 0 else { return false }
        let symbols = RawJSON.list(when["symbols"]).compactMap { $0 as? String }
        return symbols.isEmpty || symbols.contains { symbol.lowercased().hasPrefix($0.lowercased()) }
    }

    /// What an order form says when `rule` is in force and there is no stop yet.
    public static func ask(_ rule: String) -> String { "Add a stop. Your rule: \(plain(rule))." }

    static func plain(_ rule: String) -> String {
        var text = rule.trimmingCharacters(in: .whitespacesAndNewlines)
        while text.hasSuffix(".") { text.removeLast() }
        return text
    }
}

/// What was typed in a number box: 0 when it is blank, nil when it cannot be read.
public enum TypedNumber {
    public static func read(_ text: String) -> Double? {
        let raw = text.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: ",", with: ".")
        if raw.isEmpty { return 0 }
        guard raw.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == ".") }), let value = Double(raw), value.isFinite else { return nil }
        return value
    }
}

/// An order being drawn on the chart. Nothing here sends anything. `kind` is set
/// when a line is put down, never by a moving price, so what is being agreed to
/// cannot change by itself. `sl` and `tp` are 0 for none: nothing is added
/// unless the trader, or one of their own rules, asks for it.
public struct OrderDraft: Equatable {
    public var symbol: String
    public var buy: Bool
    /// "limit", "stop", or "market" for an order at the price now.
    public var kind: String
    public var entry: Double
    public var lots: Double
    public var sl: Double
    public var tp: Double
    public var account: AccountKey

    public init(symbol: String, buy: Bool, kind: String, entry: Double, lots: Double, sl: Double = 0, tp: Double = 0, account: AccountKey) {
        self.symbol = symbol; self.buy = buy; self.kind = kind; self.entry = entry; self.lots = lots
        self.sl = sl; self.tp = tp; self.account = account
    }

    public var isMarket: Bool { kind == "market" }
}

public enum OrderLine: String, CaseIterable { case entry, stop, target }

/// The same rules and words as the web chart (web/src/chart/chartOrder.ts).
public enum ChartOrder {
    public static func at(_ price: Double, _ digits: Int) -> Double {
        let f = pow(10, Double(digits))
        let scaled = price * f
        return scaled.isFinite ? scaled.rounded() / f : price
    }

    /// Below the price to buy is a limit, above it is a stop. Selling is the reverse.
    public static func kindAt(buy: Bool, price: Double, bid: Double, ask: Double) -> String {
        buy ? (price < ask ? "limit" : "stop") : (price > bid ? "limit" : "stop")
    }

    /// A new order at `price`, with no stop or target.
    public static func new(symbol: String, buy: Bool, price: Double, bid: Double, ask: Double, lots: Double, digits: Int, account: AccountKey) -> OrderDraft {
        let entry = at(price, digits)
        return OrderDraft(symbol: symbol, buy: buy, kind: kindAt(buy: buy, price: entry, bid: bid, ask: ask), entry: entry, lots: lots, account: account)
    }

    /// `d` with a stop or target where there is room for it on a chart showing `range`, ready to be dragged.
    public static func addLine(_ d: OrderDraft, _ line: OrderLine, range: Double, digits: Int) -> OrderDraft {
        let up: Double = d.buy ? 1 : -1
        var next = d
        switch line {
        case .entry: break
        case .stop: next.sl = at(d.entry - up * range * 0.1, digits)
        case .target:
            // A target starts at twice the stop's distance.
            let away = d.sl > 0 ? abs(d.entry - d.sl) * 2 : range * 0.2
            next.tp = at(d.entry + up * away, digits)
        }
        return next
    }

    /// `d` with a line at a new price. Moving the entry takes any stop and target with it.
    public static func move(_ d: OrderDraft, _ line: OrderLine, to price: Double, bid: Double, ask: Double, digits: Int) -> OrderDraft {
        let p = at(price, digits)
        var next = d
        switch line {
        case .stop: next.sl = p
        case .target: next.tp = p
        case .entry:
            let by = p - d.entry
            next.kind = kindAt(buy: d.buy, price: p, bid: bid, ask: ask)
            next.entry = p
            next.sl = d.sl == 0 ? 0 : at(d.sl + by, digits)
            next.tp = d.tp == 0 ? 0 : at(d.tp + by, digits)
        }
        return next
    }

    public static func priceOf(_ d: OrderDraft, _ line: OrderLine) -> Double {
        switch line {
        case .entry: return d.entry
        case .stop: return d.sl
        case .target: return d.tp
        }
    }

    /// A size the broker takes, nearest to `lots`.
    public static func brokerLots(_ lots: Double, _ spec: CoreSpec) -> Double {
        let step = spec.volumeStep > 0 ? spec.volumeStep : 0.01
        let steps = ((lots.isFinite ? lots : 0) / step).rounded()
        return at(max(min(steps * step, spec.volumeMax), spec.volumeMin), 8)
    }

    /// Why a size someone set cannot be sent, or nil. It is never moved into the broker's range: a price typed
    /// as lots would become the largest order there is.
    public static func sizeProblem(_ lots: Double, _ spec: CoreSpec) -> String? {
        guard lots.isFinite, lots > 0 else { return "Enter a size in lots." }
        if lots > spec.volumeMax + 1e-9 { return "The most you can enter is \(Format.volume(spec.volumeMax)) lots." }
        if lots < spec.volumeMin - 1e-9 { return "The least you can enter is \(Format.volume(spec.volumeMin)) lots." }
        let steps = lots / (spec.volumeStep > 0 ? spec.volumeStep : 0.01)
        return abs(steps - steps.rounded()) > 1e-6 ? "The size must go up in steps of \(Format.volume(spec.volumeStep)) lots." : nil
    }

    /// Why this order cannot be sent as it is drawn, in words, or nil when it can.
    public static func problem(_ d: OrderDraft, bid: Double, ask: Double, spec: CoreSpec, stopRule: String?) -> String? {
        guard bid > 0, ask > 0 else { return "Waiting for a live price." }
        if !d.isMarket {
            guard d.entry > 0 else { return "Enter the price." }
            if kindAt(buy: d.buy, price: d.entry, bid: bid, ask: ask) != d.kind {
                return "The price has passed your entry, so this can\u{2019}t be a \(d.kind) there now. Move the entry, or cancel."
            }
        }
        // A market order is measured from the price it would fill at now.
        let entry = d.isMarket ? (d.buy ? ask : bid) : d.entry
        if d.sl == 0, let stopRule { return StopRules.ask(stopRule) }
        guard d.sl >= 0 else { return "Enter the stop, or remove it." }
        guard d.tp >= 0 else { return "Enter the target, or remove it." }
        if d.sl > 0 && (d.buy ? d.sl >= entry : d.sl <= entry) { return "The stop must be \(d.buy ? "below" : "above") the entry." }
        if d.tp > 0 && (d.buy ? d.tp <= entry : d.tp >= entry) { return "The target must be \(d.buy ? "above" : "below") the entry." }
        return sizeProblem(d.lots, spec)
    }

    /// What the order is, in words: "Buy limit".
    public static func words(_ d: OrderDraft) -> String { "\(d.buy ? "Buy" : "Sell") \(d.isMarket ? "now" : d.kind)" }

    /// Money at the stop or target. Nil when there is none, or when the broker has not said what a tick is worth.
    public static func money(_ d: OrderDraft, _ line: OrderLine, _ spec: CoreSpec) -> Double? {
        let level = priceOf(d, line)
        guard spec.tickSize > 0, spec.tickValue > 0, d.entry > 0, level > 0, d.lots > 0 else { return nil }
        return (level - d.entry) * (d.buy ? 1 : -1) * d.lots * spec.tickValue / spec.tickSize
    }

    /// The engine's command for this order.
    public static func command(_ d: OrderDraft) throws -> Data {
        if d.isMarket { return try OrderCommand.market(symbol: d.symbol, buy: d.buy, volume: d.lots, sl: d.sl, tp: d.tp) }
        return try OrderCommand.pending(symbol: d.symbol, kind: "\(d.buy ? "buy" : "sell")_\(d.kind)", volume: d.lots,
                                        price: d.entry, sl: d.sl, tp: d.tp)
    }
}

/// The engine's own order commands, and the route each one takes.
public enum OrderCommand {
    public static func market(symbol: String, buy: Bool, volume: Double, sl: Double, tp: Double, comment: String = "chart") throws -> Data {
        try RawJSON.data(["type": "market", "symbol": symbol, "side": buy ? "buy" : "sell", "volume": volume,
                          "sl": sl, "tp": tp, "comment": comment] as [String: Any])
    }

    public static func pending(symbol: String, kind: String, volume: Double, price: Double, sl: Double, tp: Double,
                               stopLimit: Double = 0, expiry: Int64 = 0, comment: String = "chart") throws -> Data {
        try RawJSON.data(["type": "pending", "symbol": symbol, "kind": kind, "volume": volume, "price": price,
                          "stop_limit": stopLimit, "sl": sl, "tp": tp, "expiry": expiry, "comment": comment] as [String: Any])
    }

    /// A new order with no stop. A stop-limit order always needs one.
    public static func withoutStop(_ command: [String: Any]) -> Bool {
        RawJSON.number(command["sl"]) == 0 && !(RawJSON.text(command["kind"]) ?? "").hasSuffix("stop_limit")
    }

    /// The bytes to send for an order placed by hand, and to keep until its result is known.
    public static func body(_ command: Data, id: String) throws -> Data {
        try RawJSON.data(["client_mutation_id": id, "command": RawJSON.object(command)] as [String: Any])
    }

    /// Where a saved body goes: with no stop it takes the route that allows
    /// that. Read from the body itself, so a resend always goes the way the
    /// first one did. The trader's own rules are checked on both.
    public static func path(body: Data) throws -> String {
        withoutStop(RawJSON.dict(try RawJSON.object(body)["command"])) ? "/one-click" : "/mutate"
    }
}

/// Whether Buy and Sell may stop asking. Turning it on is asked about once; turning it off never is.
public enum OneClickWords {
    public static let key = "one_click"
    public static let title = "Turn on 1-click trading?"
    public static let yes = "Turn on 1-click"
    public static let no = "Keep asking me"
    public static let off = "1-click is off. Every order asks first."
    public static let on = "1-click is on. Buy, Sell and Move winners to breakeven are sent at once."

    public static func body(account: String, stopRule: String?) -> String {
        let who = account.trimmingCharacters(in: .whitespaces)
        let rules = stopRule.map { "Your rule still counts: \(StopRules.plain($0))." } ?? "Your own rules still apply."
        return (who.isEmpty ? "" : "\(who). ") + "Buy, Sell and Move winners to breakeven are sent at once, without asking. " + rules
    }
}
