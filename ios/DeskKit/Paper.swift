import Foundation

// Paper accounts (`/v1/paper/*`): the hub holds the pretend money and fills at
// live prices. A paper account is turned into the same `CoreState` an MT5
// account reports, so Trades, the chart and History treat both alike.

public struct PaperPosition: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var symbol: String
    public var side: String
    public var volume: Double
    public var entryPrice: Double
    /// Nil while the market has no live price.
    public var markPrice: Double?
    public var sl: Double
    public var tp: Double
    public var floatingPnl: Double?
    public var openedMs: Int64
    public var comment: String

    public var isBuy: Bool { side.lowercased() == "buy" }

    enum K: String, CodingKey { case id, symbol, side, volume, entry_price, mark_price, sl, tp, floating_pnl, opened_ms, comment }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.decode(Int64.self, forKey: .id)
        symbol = try c.decode(String.self, forKey: .symbol)
        side = try c.decode(String.self, forKey: .side)
        volume = try c.decode(Double.self, forKey: .volume)
        entryPrice = try c.decode(Double.self, forKey: .entry_price)
        markPrice = try c.optional(.mark_price)
        sl = try c.value(.sl, 0)
        tp = try c.value(.tp, 0)
        floatingPnl = try c.optional(.floating_pnl)
        openedMs = try c.value(.opened_ms, 0)
        comment = try c.value(.comment, "")
    }
}

public struct PaperOrder: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var symbol: String
    public var kind: String
    public var volume: Double
    public var price: Double
    public var sl: Double
    public var tp: Double
    public var createdMs: Int64
    public var comment: String

    public var isBuy: Bool { kind.hasPrefix("buy") }

    enum K: String, CodingKey { case id, symbol, kind, volume, price, sl, tp, created_ms, comment }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.decode(Int64.self, forKey: .id)
        symbol = try c.decode(String.self, forKey: .symbol)
        kind = try c.decode(String.self, forKey: .kind)
        volume = try c.decode(Double.self, forKey: .volume)
        price = try c.decode(Double.self, forKey: .price)
        sl = try c.value(.sl, 0)
        tp = try c.value(.tp, 0)
        createdMs = try c.value(.created_ms, 0)
        comment = try c.value(.comment, "")
    }
}

/// A market that can be valued in the account's currency now.
public struct PaperMarket: Decodable, Equatable {
    public var symbol: String
    public var digits: Int
    public var contractSize: Double
    /// Money per whole unit of price, for one lot.
    public var perUnit: Double

    enum CodingKeys: String, CodingKey { case symbol, digits, contractSize = "contract_size", perUnit = "per_unit" }
}

public struct PaperTrade: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var symbol: String
    public var side: String
    public var volume: Double
    public var entryPrice: Double
    public var exitPrice: Double
    public var pnl: Double
    public var reason: String
    public var openedMs: Int64
    public var closedMs: Int64

    enum K: String, CodingKey { case id, symbol, side, volume, entry_price, exit_price, pnl, reason, opened_ms, closed_ms }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.decode(Int64.self, forKey: .id)
        symbol = try c.decode(String.self, forKey: .symbol)
        side = try c.decode(String.self, forKey: .side)
        volume = try c.decode(Double.self, forKey: .volume)
        entryPrice = try c.decode(Double.self, forKey: .entry_price)
        exitPrice = try c.decode(Double.self, forKey: .exit_price)
        pnl = try c.decode(Double.self, forKey: .pnl)
        reason = try c.value(.reason, "")
        openedMs = try c.value(.opened_ms, 0)
        closedMs = try c.value(.closed_ms, 0)
    }
}

public struct PaperQuote: Decodable, Equatable {
    public var symbol: String
    public var bid: Double
    public var ask: Double
    /// What the quote really is when it is not the market's own bid and ask.
    public var note: String

    enum K: String, CodingKey { case symbol, bid, ask, note }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        symbol = try c.decode(String.self, forKey: .symbol)
        bid = try c.value(.bid, 0)
        ask = try c.value(.ask, 0)
        note = try c.value(.note, "")
    }
}

public struct PaperAccount: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var name: String
    public var currency: String
    public var startingBalance: Double
    public var balance: Double
    public var equity: Double
    public var floatingPnl: Double
    public var marginUsed: Double
    public var freeMargin: Double
    public var marginLevelPct: Double
    public var peakEquity: Double
    public var dayStartEquity: Double
    public var dailyDdPct: Double
    public var maxDdPct: Double
    public var profitPct: Double
    public var leverage: Double
    public var dailyDdLimitPct: Double
    public var maxDdLimitPct: Double
    public var profitTargetPct: Double
    public var status: String
    /// Open positions with no live price: equity leaves them out.
    public var unpriced: Int
    public var positions: [PaperPosition]
    public var orders: [PaperOrder]
    public var markets: [PaperMarket]
    public var recentTrades: [PaperTrade]

    public static let server = "Paper"
    /// The hub numbers positions and waiting orders apart; here they share one list.
    public static let orderOffset: Int64 = 1_000_000_000
    /// The most closed trades the hub lists with an account.
    public static let tradesKept = 40
    public static let most = 10

    enum K: String, CodingKey {
        case id, name, currency, starting_balance, balance, equity, floating_pnl, margin_used, free_margin, margin_level_pct
        case peak_equity, day_start_equity, daily_dd_pct, max_dd_pct, profit_pct, leverage, daily_dd_limit_pct, max_dd_limit_pct
        case profit_target_pct, status, unpriced, positions, orders, markets, recent_trades
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.decode(Int64.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        currency = try c.value(.currency, "USD")
        startingBalance = try c.value(.starting_balance, 0)
        balance = try c.decode(Double.self, forKey: .balance)
        equity = try c.decode(Double.self, forKey: .equity)
        floatingPnl = try c.value(.floating_pnl, 0)
        marginUsed = try c.value(.margin_used, 0)
        freeMargin = try c.value(.free_margin, 0)
        marginLevelPct = try c.value(.margin_level_pct, 0)
        peakEquity = try c.value(.peak_equity, 0)
        dayStartEquity = try c.value(.day_start_equity, 0)
        dailyDdPct = try c.value(.daily_dd_pct, 0)
        maxDdPct = try c.value(.max_dd_pct, 0)
        profitPct = try c.value(.profit_pct, 0)
        leverage = try c.value(.leverage, 100)
        dailyDdLimitPct = try c.value(.daily_dd_limit_pct, 0)
        maxDdLimitPct = try c.value(.max_dd_limit_pct, 0)
        profitTargetPct = try c.value(.profit_target_pct, 0)
        status = try c.value(.status, "")
        unpriced = try c.value(.unpriced, 0)
        positions = try c.value(.positions, [])
        orders = try c.value(.orders, [])
        markets = try c.value(.markets, [])
        recentTrades = try c.value(.recent_trades, [])
    }

    public var key: AccountKey { .paper(id: String(id)) }

    public var statusWords: String {
        switch status {
        case "", "active": return "\u{25CF} Active"
        case "passed": return "\u{2713} Passed: profit target reached"
        default: return "\u{25B2} Limit hit: new trades are blocked until you reset it"
        }
    }

    /// This account as the app's other screens read one.
    public func state(quotes: [PaperQuote], nowMs: Int64) -> CoreState {
        var s = CoreState()
        s.login = id; s.accountMode = "demo"; s.server = PaperAccount.server; s.serverUtcOffsetSeconds = 0
        s.currency = currency; s.balance = balance; s.equity = equity
        s.margin = marginUsed; s.marginFree = freeMargin; s.marginLevel = marginLevelPct
        s.timestampMs = nowMs
        s.positions = positions.map { p in
            var out = CorePosition(ticket: p.id, symbol: p.symbol, side: p.side, volume: p.volume, priceOpen: p.entryPrice,
                                   sl: p.sl, tp: p.tp, profit: p.floatingPnl ?? 0)
            out.timeOpen = p.openedMs / 1000
            out.comment = p.comment
            return out
        }
        s.orders = orders.map { o in
            CoreOrder(ticket: PaperAccount.orderOffset + o.id, symbol: o.symbol, kind: o.kind, volume: o.volume, price: o.price,
                      sl: o.sl, tp: o.tp, timeSetup: o.createdMs / 1000, comment: o.comment)
        }
        for m in markets {
            let tick = pow(10, -Double(m.digits))
            let mid = quotes.first { $0.symbol == m.symbol }?.bid ?? 0
            s.specs[m.symbol] = CoreSpec(symbol: m.symbol, digits: m.digits, point: tick, tickSize: tick,
                                         tickValue: m.perUnit * tick, referencePrice: mid)
            s.specs[m.symbol]?.contractSize = m.contractSize
        }
        // The hub lists only prices it will fill at now, so each is as fresh as its answer.
        for q in quotes where q.bid > 0 && q.ask > 0 {
            s.quotes[q.symbol] = CoreTick(symbol: q.symbol, timeMs: nowMs, bid: q.bid, ask: q.ask)
        }
        var engine = EngineStatus()
        engine.engineId = "paper"; engine.armed = true; engine.transport = "paper"; engine.transportUp = true; engine.staleMs = 0
        s.engine = engine
        return s
    }

    /// Closed trades and open ones as the deals a broker would list. Parts of
    /// one trade share the moment it was opened.
    public func deals() -> [CoreDeal] {
        struct Part { var id: Int64; var volume: Double; var symbol: String; var side: String; var entry: Double; var openedMs: Int64 }
        var parts: [String: Part] = [:]
        var out: [CoreDeal] = []
        func add(_ id: Int64, _ symbol: String, _ side: String, _ entry: Double, _ openedMs: Int64, _ volume: Double) -> Int64 {
            let key = "\(openedMs) \(symbol) \(side)"
            var p = parts[key] ?? Part(id: id, volume: 0, symbol: symbol, side: side, entry: entry, openedMs: openedMs)
            p.volume += volume
            parts[key] = p
            return p.id
        }
        for p in positions { _ = add(p.id, p.symbol, p.side, p.entryPrice, p.openedMs, p.volume) }
        for t in recentTrades {
            let position = add(t.openedMs, t.symbol, t.side, t.entryPrice, t.openedMs, t.volume)
            out.append(CoreDeal(ticket: t.id * 2 + 1, positionId: position, symbol: t.symbol, side: t.side == "buy" ? "sell" : "buy", entry: "out",
                                volume: t.volume, price: t.exitPrice, profit: t.pnl, time: t.closedMs / 1000, comment: t.reason))
        }
        for p in parts.values {
            out.append(CoreDeal(ticket: p.id * 2, positionId: p.id, symbol: p.symbol, side: p.side, entry: "in",
                                volume: TradeMath.tidy(p.volume), price: p.entry, time: p.openedMs / 1000))
        }
        return out.sorted { $0.time != $1.time ? $0.time < $1.time : $0.ticket < $1.ticket }
    }
}

public struct PaperList: Decodable, Equatable {
    public var accounts: [PaperAccount]
    public var symbols: [PaperQuote]

    enum K: String, CodingKey { case accounts, symbols }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        accounts = try c.value(.accounts, [])
        symbols = try c.value(.symbols, [])
    }
}

/// The form for a new paper account, and what is wrong with it in words.
public struct PaperForm: Equatable {
    public var name = "Paper 10k"
    public var currency = "USD"
    public var balance = "10000"
    public var leverage = "100"
    public var daily = ""
    public var overall = ""
    public var goal = ""

    public init() {}

    public static let presets: [(label: String, balance: String, leverage: String, daily: String, overall: String, goal: String)] = [
        ("10k personal", "10000", "100", "", "", ""),
        ("100k prop 5/10", "100000", "100", "5", "10", "10"),
        ("50k prop 4/8", "50000", "100", "4", "8", "8"),
    ]

    public mutating func use(preset i: Int) {
        let p = PaperForm.presets[i]
        let words = p.label.split(separator: " ").filter { $0 != "personal" }.prefix(2).joined(separator: " ")
        name = "Paper \(words)"
        balance = p.balance; leverage = p.leverage; daily = p.daily; overall = p.overall; goal = p.goal
    }

    public var problem: String? {
        if name.trimmingCharacters(in: .whitespaces).isEmpty { return "Give the account a name." }
        guard let b = TypedNumber.read(balance), b >= 100, b <= 10_000_000 else { return "The balance must be from 100 to 10,000,000." }
        guard let l = TypedNumber.read(leverage), l >= 1, l <= 2000 else { return "The leverage must be from 1 to 2,000." }
        for (label, text) in [("daily loss limit", daily), ("overall loss limit", overall), ("profit target", goal)] {
            guard let v = TypedNumber.read(text), v <= 100 else { return "The \(label) must be a percentage from 0 to 100, or empty for none." }
        }
        return nil
    }

    public func json() throws -> Data {
        if let problem { throw TradeProblem(problem) }
        func n(_ text: String) -> Any { RawJSON.wire(TypedNumber.read(text) ?? 0) }
        return try RawJSON.data(["name": name.trimmingCharacters(in: .whitespaces), "currency": currency, "starting_balance": n(balance),
                                 "leverage": n(leverage), "daily_dd_limit_pct": n(daily), "max_dd_limit_pct": n(overall),
                                 "profit_target_pct": n(goal)] as [String: Any])
    }
}

public enum PaperOrders {
    /// The body of a new paper order. A stop, target or price of 0 is left out:
    /// there is none. `id` is the order's own number.
    public static func body(_ d: OrderDraft, id: String) throws -> Data {
        var o: [String: Any] = ["symbol": d.symbol, "side": d.buy ? "buy" : "sell", "volume": d.lots, "comment": "chart", "client_mutation_id": id]
        if d.sl > 0 { o["sl"] = d.sl }
        if d.tp > 0 { o["tp"] = d.tp }
        if !d.isMarket { o["price"] = d.entry }
        return try RawJSON.data(o)
    }

    /// Sends a new order. When the answer is lost it asks again with the same
    /// bytes, so the same number, and the hub never places it twice: at most
    /// two more times, and never after the hub has said no.
    public static func placeOnce<T>(_ body: Data, wait: (Int) async throws -> Void = PaperOrders.pause,
                                    send: (Data) async throws -> T) async throws -> T {
        var again = 0
        while true {
            do { return try await send(body) } catch {
                if error is CancellationError || again >= 2 || saidNo(error) { throw error }
                try await wait(again)
                again += 1
            }
        }
    }

    public static func pause(_ again: Int) async throws {
        try await Task.sleep(nanoseconds: UInt64(600 * (again + 1)) * 1_000_000)
    }

    /// The hub answered and refused: nothing happened.
    public static func saidNo(_ error: Error) -> Bool {
        guard let e = error as? HubError else { return false }
        return (400..<500).contains(e.status)
    }

    public static func problem(_ error: Error) -> String {
        if error is TradeProblem { return error.localizedDescription }
        guard saidNo(error) else {
            return "The paper account did not answer, so this order may or may not be in. Look at Trades before you send it again."
        }
        guard let e = error as? HubError else { return error.localizedDescription }
        return e.status == 400 || e.status == 409 || e.status == 422 ? e.message : HubWords.problem(e, brand: "the server")
    }
}
