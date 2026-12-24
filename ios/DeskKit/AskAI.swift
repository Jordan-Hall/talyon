import Foundation

// The brand's AI (`/v1/ai/*`; web/src/pages/ai-desk.tsx): its view of a market
// and answers to questions. Nothing here places a trade.

/// What it makes of one market.
public struct AiView: Equatable, Identifiable {
    public struct Exit: Equatable { public var stop, first, second, breakeven, trailing: String }

    public var symbol, action, explanation, rule: String
    public var buy, sell, flat, entry, stop, target, reward, score, unseenFactor: Double
    public var allowed: Bool
    public var blocks, drivers: [String]
    public var exit: Exit?
    public var id: String { symbol }

    init?(_ d: JSONDoc) {
        symbol = Doc.str(d["symbol"])
        guard !symbol.isEmpty else { return nil }
        action = Doc.str(d["action"]); explanation = Doc.str(d["explanation"]); rule = Doc.str(d["matched_rule"])
        buy = Doc.num(d["p_buy"]); sell = Doc.num(d["p_sell"]); flat = Doc.num(d["p_flat"])
        entry = Doc.num(d["entry"]); stop = Doc.num(d["stop_loss"]); target = Doc.num(d["take_profit"]); reward = Doc.num(d["rr"]); unseenFactor = Doc.num(d["model_unseen_pf"])
        let limits = Doc.obj(d["discipline"])
        score = Doc.num(limits["score"]); blocks = Doc.words(limits["blocks"])
        allowed = (action == "BUY" || action == "SELL") && Doc.isTrue(limits["allow_execution"])
        drivers = Doc.docs(d["top_drivers"]).map { "\(Doc.str($0["feature"])) (\(Format.number(Doc.num($0["value"])))): \(Doc.str($0["note"]))" }
        if Doc.has(d, "exit_plan") {
            let p = Doc.obj(d["exit_plan"])
            func level(_ price: String, _ times: String?, _ why: String) -> String {
                "\(AiView.price(Doc.num(p[price])))\(times.map { " (\(Format.number(Doc.num(p[$0])))R)" } ?? ""). \(Doc.str(p[why]))"
            }
            exit = Exit(stop: level("sl", nil, "sl_reason"), first: level("tp1", "tp1_rr", "tp1_reason"), second: level("tp2", "tp2_rr", "tp2_reason"),
                        breakeven: Doc.str(p["breakeven_trigger"]), trailing: Doc.str(p["trailing_rule"]))
        }
    }

    public var isBuy: Bool { action == "BUY" }
    /// Its call in words, never the colour alone.
    public var call: String { action == "BUY" ? "\u{25B2} Buy" : action == "SELL" ? "\u{25BC} Sell" : "\u{25CB} Wait" }
    public var chances: String { "\(Self.share(buy)) buy, \(Self.share(sell)) sell, \(Self.share(flat)) neither" }
    private static func share(_ v: Double) -> String { "\(Format.number(v * 100, digits: 0))%" }
    public static func price(_ v: Double) -> String { v == 0 || !v.isFinite ? "\u{2014}" : Format.number(v, digits: v >= 500 ? 2 : v >= 20 ? 3 : 5) }
}

/// When the AI should say wait. They bind its ideas, not the trader's own orders.
public struct AiLimits: Equatable {
    public struct Limit: Identifiable { public var key: String, label: String, least: Double, most: Double, usual: Double; public var id: String { key } }
    public static let all = [
        Limit(key: "risk_per_trade_pct", label: "Risk per trade (%)", least: 0.1, most: 3, usual: 0.5),
        Limit(key: "max_daily_loss_pct", label: "Daily loss cap (%)", least: 0.5, most: 10, usual: 2),
        Limit(key: "max_consecutive_losses", label: "Most losses in a row", least: 1, most: 10, usual: 3),
        Limit(key: "max_spread_r", label: "Widest spread (R)", least: 0.05, most: 0.5, usual: 0.25),
        Limit(key: "min_rr", label: "Least reward for the risk (R)", least: 1, most: 4, usual: 1.25),
        Limit(key: "current_daily_loss_pct", label: "Lost today (%)", least: 0, most: 20, usual: 0),
        Limit(key: "current_consecutive_losses", label: "Losses in a row now", least: 0, most: 10, usual: 0),
    ]
    private var values = Dictionary(uniqueKeysWithValues: AiLimits.all.map { ($0.key, $0.usual) })
    public init() {}
    public subscript(key: String) -> Double { values[key] ?? 0 }

    /// Nil when it was taken, otherwise why not.
    public mutating func set(_ key: String, _ value: Double) -> String? {
        guard let l = Self.all.first(where: { $0.key == key }) else { return nil }
        guard value >= l.least, value <= l.most else { return "\(l.label): \(Format.volume(l.least)) to \(Format.volume(l.most))." }
        if key.contains("consecutive"), value != value.rounded() { return "\(l.label): a whole number." }
        values[key] = value
        return nil
    }
    /// How today went on the paper account.
    public mutating func today(_ account: PaperAccount) {
        values["current_daily_loss_pct"] = min(20, max(0, (account.dailyDdPct * 100).rounded() / 100))
        values["current_consecutive_losses"] = Double(min(10, account.recentTrades.prefix { $0.pnl < 0 }.count))
    }
    public var body: JSONDoc {
        var d: JSONDoc = [:]
        for (key, value) in values { if key.contains("consecutive") { d[key] = Int(value) } else { d[key] = value } }
        return d
    }
}

public struct AiAnswer: Equatable, Identifiable {
    public let id = UUID()
    public var question, answer, tip: String
    public var bullets: [String]
    public var view: AiView?
    init(_ d: JSONDoc) {
        question = Doc.str(d["question"]); answer = Doc.str(d["answer"]); tip = Doc.str(d["discipline_tip"]); bullets = Doc.words(d["bullets"]); view = AiView(Doc.obj(d["decision"]))
    }
}

/// The markets it covers, and how each model and rule did on data it had not seen.
public struct AiRecord: Equatable {
    public struct Line: Equatable, Identifiable { public let id = UUID(); public var title, words, pine, rust: String }
    public var symbols: [String]
    public var models, rules, lessons: [Line]

    static func parse(_ data: Data) throws -> AiRecord {
        let d = try RawJSON.object(data)
        func unseen(_ o: JSONDoc) -> String { "On unseen data: profit factor \(Format.number(Doc.num(o["unseen_pf"]))), \(BacktestWords.r(Doc.num(o["unseen_net_r"])))." }
        func way(_ o: JSONDoc) -> String { ["buy", "long"].contains(Doc.str(o["side"]).lowercased()) ? "\u{25B2} Buy" : "\u{25BC} Sell" }
        return AiRecord(symbols: Doc.words(d["supported_symbols"]),
                        models: Doc.docs(d["models"]).map { Line(title: "\(Doc.str($0["symbol"])), \(Doc.str($0["horizon"]))", words: "\(unseen($0)) \(Doc.count($0["params"])) settings.", pine: "", rust: "") },
                        rules: Doc.docs(d["rules"]).map { Line(title: "\(Doc.str($0["symbol"])) \(way($0)), \(Doc.str($0["horizon_tag"]))", words: "\(Doc.str($0["rule_text"])) \(unseen($0))", pine: "", rust: "") },
                        lessons: Doc.docs(d["teachings"]).map { Line(title: "\(Doc.str($0["symbol"])) \(way($0)), \(Doc.str($0["horizon"]))", words: "\(Doc.str($0["plain_english"])) \(unseen($0))", pine: Doc.str($0["pine_script"]), rust: Doc.str($0["rust_code"])) })
    }
}

public enum AiHold: String, CaseIterable {
    case auto, scalp, swing
    public var label: String { self == .auto ? "15 minutes" : self == .scalp ? "5 minutes" : "1 hour" }
}

extension HubClient {
    public func aiRecord() async throws -> AiRecord { try AiRecord.parse(try await authed("GET", "/v1/ai/models")) }
    public func aiScan() async throws -> [AiView] { Doc.docs(try RawJSON.object(try await authed("GET", "/v1/ai/scan"))["decisions"]).compactMap { AiView($0) } }
    public func aiView(_ symbol: String, _ hold: AiHold, _ limits: AiLimits) async throws -> AiView? {
        let body: JSONDoc = ["symbol": symbol, "mode": hold.rawValue, "discipline": limits.body]
        return AiView(Doc.obj(try RawJSON.object(try await authed("POST", "/v1/ai/decide", body: try RawJSON.data(body)))["decision"]))
    }
    public func aiAsk(_ question: String, _ symbol: String, _ hold: AiHold, _ limits: AiLimits) async throws -> AiAnswer {
        let words = question.trimmed
        guard !words.isEmpty, words.utf8.count <= 1000 else { throw ConnectionProblem("Ask a question of up to 1,000 characters.") }
        let body: JSONDoc = ["question": words, "symbol": symbol, "mode": hold.rawValue, "discipline": limits.body]
        return AiAnswer(Doc.obj(try RawJSON.object(try await authed("POST", "/v1/ai/ask", body: try RawJSON.data(body)))["answer"]))
    }
}

// MARK: - the AI on this computer

/// An order the trader asked their own AI to write down. It is only ever drawn
/// on the chart, where the trader checks it, changes it and sends it.
public enum AiOrder {
    public struct Reading: Equatable {
        public var symbol: String
        public var buy: Bool
        /// Nil for an order at the price now.
        public var price: Double?
        public var lots, stop, target: Double?
        /// What it added that nobody asked for. These are left out.
        public var leftOut: [String] = []
        public init(symbol: String, buy: Bool, price: Double? = nil, lots: Double? = nil, stop: Double? = nil, target: Double? = nil) {
            self.symbol = symbol; self.buy = buy; self.price = price; self.lots = lots; self.stop = stop; self.target = target
        }
        public var words: String {
            "\(buy ? "\u{25B2} Buy" : "\u{25BC} Sell") \(lots.map { "\(Format.volume($0)) lots of " } ?? "")\(symbol) \(price.map { "at \(Format.volume($0))" } ?? "at the price now")"
                + (stop.map { ", stop \(Format.volume($0))" } ?? ", no stop") + (target.map { ", target \(Format.volume($0))" } ?? ", no target")
        }
    }

    private static let open = "```order"
    /// Told to the AI with each question.
    public static let howTo = "You cannot place, change or close any trade. Only when the trader asks you to write down an order, end your answer with one block that starts with ```order and ends with ```, "
        + "holding JSON such as {\"market\":\"XAUUSD\",\"side\":\"buy\",\"price\":2650.5}. Use price only for a waiting order. Add lots, stop or target only if the trader asked for one. "
        + "The app draws it on the chart and the trader decides."

    /// The account as the AI is told it: no name, number or server.
    public static func account(_ s: CoreState, paper: Bool) -> [String: Any] {
        ["kind": paper ? "paper" : s.accountMode ?? "unknown", "currency": s.currency, "balance": s.balance, "equity": s.equity, "free_margin": s.marginFree,
         "open_trades": s.positions.prefix(50).map { ["market": $0.symbol, "side": $0.isBuy ? "buy" : "sell", "lots": $0.volume, "opened_at": $0.priceOpen, "stop": $0.sl, "target": $0.tp, "profit": $0.net] as [String: Any] },
         "waiting_orders": s.orders.prefix(50).map { ["market": $0.symbol, "kind": $0.kind, "lots": $0.volume, "price": $0.price, "stop": $0.sl, "target": $0.tp] as [String: Any] }]
    }

    /// The answer without its order block, which is shown as a card instead.
    public static func shown(_ text: String) -> String {
        guard let from = text.range(of: open) else { return text }
        let rest = text[from.upperBound...]
        let after = rest.range(of: "```").map { String(rest[$0.upperBound...]) } ?? ""
        return (String(text[..<from.lowerBound]) + after).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The order in an answer; nil when there is none, or when any part of it cannot be read.
    public static func read(_ text: String, asked: [String]) -> Reading? {
        guard let from = text.range(of: open), let to = text[from.upperBound...].range(of: "```"),
              let d = try? RawJSON.object(Data(text[from.upperBound..<to.lowerBound].utf8)) else { return nil }
        let symbol = Doc.str(d["market"]).trimmed, side = Doc.str(d["side"]).lowercased()
        guard !symbol.isEmpty, side == "buy" || side == "sell" else { return nil }
        var found: [String: Double] = [:]
        for key in ["price", "lots", "stop", "target"] where Doc.has(d, key) {
            // A price that is not a plain number is not guessed at.
            guard let v = RawJSON.number(d[key]), v >= 0 else { return nil }
            if v > 0 { found[key] = v }
        }
        var out = Reading(symbol: symbol, buy: side == "buy", price: found["price"])
        func take(_ key: String, _ words: [String]) -> Double? {
            guard let v = found[key] else { return nil }
            if wanted(v, words, asked) { return v }
            out.leftOut.append("\(key) \(Format.volume(v))")
            return nil
        }
        out.lots = take("lots", ["lot", "lots", "size", "risk"])
        out.stop = take("stop", ["stop", "sl"])
        out.target = take("target", ["target", "tp", "profit"])
        return out
    }

    /// Whether the trader asked for this: they said the number, or the word without "no" before it.
    static func wanted(_ value: Double, _ names: [String], _ asked: [String]) -> Bool {
        for line in asked.reversed() {
            var text = line.lowercased().replacingOccurrences(of: "'", with: "").replacingOccurrences(of: "\u{2019}", with: "")
            // These are kinds of order, not a stop on one.
            for kind in ["buy stop", "sell stop", "stop order", "stop limit"] { text = text.replacingOccurrences(of: kind, with: " ") }
            let words = text.split { !($0.isLetter || $0.isNumber || $0 == "." || $0 == ",") }.map { $0.trimmingCharacters(in: CharacterSet(charactersIn: ".,")) }
            for (i, word) in words.enumerated() where names.contains(word) {
                return !words[max(0, i - 2)..<i].contains { ["no", "without", "dont", "not"].contains($0) }
            }
            if words.contains(where: { Double($0.replacingOccurrences(of: ",", with: "")) == value }) { return true }
        }
        return false
    }

    /// The order to draw, on this account's own market.
    public static func draft(_ r: Reading, state: CoreState, account: AccountKey, lots usual: (String, CoreSpec) -> Double) -> Result<OrderDraft, ConnectionProblem> {
        guard let symbol = BrandSymbols.resolve(r.symbol.uppercased(), broker: state.specs.keys.sorted()), let spec = state.specs[symbol] else {
            return .failure(ConnectionProblem("This account does not offer \(r.symbol)."))
        }
        guard let quote = state.quotes[symbol], quote.bid > 0, quote.ask > 0 else { return .failure(ConnectionProblem("There is no price for \(symbol) yet. Open its chart and try again.")) }
        let lots = r.lots.map { ChartOrder.brokerLots($0, spec) } ?? usual(symbol, spec)
        var d = ChartOrder.new(symbol: symbol, buy: r.buy, price: r.price ?? (r.buy ? quote.ask : quote.bid), bid: quote.bid, ask: quote.ask, lots: lots, digits: spec.digits, account: account)
        if r.price == nil { d.kind = "market" }
        d.sl = r.stop.map { ChartOrder.at($0, spec.digits) } ?? 0
        d.tp = r.target.map { ChartOrder.at($0, spec.digits) } ?? 0
        return .success(d)
    }
}
