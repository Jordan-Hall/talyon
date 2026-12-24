import Foundation

/// A strategy's replay on recent candles in words, as the web says it.
public enum BacktestWords {
    /// "▲ +2.40R", "▼ −1.10R", "0.00R": sign and arrow, never colour alone.
    public static func r(_ value: Double) -> String { signed(value) + "R" }
    private static func signed(_ value: Double, suffix: String = "") -> String {
        let body = Format.number(abs(value))
        if value >= 0.005 { return "\u{25B2} +\(body)\(suffix)" }
        if value <= -0.005 { return "\u{25BC} \u{2212}\(body)\(suffix)" }
        return "0.00\(suffix)"
    }
    static func grouped(_ value: Double, _ currency: String) -> String {
        let whole = Swift.max(-1e15, Swift.min(1e15, value.isFinite ? value.rounded() : 0))
        let text = Int(abs(whole)).formatted(.number.locale(Locale(identifier: "en_GB")))
        return "\(whole < 0 ? "\u{2212}" : "")\(text)\(currency.isEmpty ? "" : " \(currency)")"
    }

    public static func quality(_ result: JSONDoc) -> String {
        switch Doc.str(result["data_quality"]) {
        case "ticks": return "Real ticks"
        case "m1": return "One-minute path"
        default: return "Candles only"
        }
    }
    private static func share(_ wins: Double, _ losses: Double) -> String {
        wins + losses > 0 ? "\(Int((wins * 100 / (wins + losses)).rounded()))%" : "\u{2014}"
    }
    public static func headline(_ result: JSONDoc) -> String {
        "\(Doc.plain(Doc.num(result["trades"]))) trades \u{00B7} \(r(Doc.num(result["total_r"]))) \u{00B7} Won \(share(Doc.num(result["wins"]), Doc.num(result["losses"])))"
    }
    /// The plain verdict, never claiming more than past candles can show.
    public static func verdict(_ result: JSONDoc) -> (text: String, detail: String, good: Bool) {
        let trades = Doc.num(result["trades"]), signals = Doc.num(result["signals"]), total = Doc.num(result["total_r"])
        if trades == 0 && signals == 0 { return ("No trades in this history", "No signals on these candles. Try another timeframe or another entry.", false) }
        if trades == 0 {
            let why = Doc.obj(result["blocked"]).compactMap { key, v in RawJSON.number(v).map { (key, $0) } }.sorted { $0.1 > $1.1 }
                .map { "\(StrategyLab.blockWords($0.0)) (\(Doc.plain($0.1)))" }.joined(separator: ", ")
            return ("Signals came, none were taken", "\(Doc.plain(signals)) signals, all skipped\(why.isEmpty ? "" : ": \(why)").", false)
        }
        if trades < 20 { return ("Too few trades to judge", "\(Doc.plain(trades)) trades cannot tell luck from an edge. Treat it as untested.", false) }
        if total <= 0 { return ("Lost over this history", "\(r(total)) over \(Doc.plain(trades)) trades, after costs. Don\u{2019}t turn this on.", false) }
        return ("Made money on past candles, after costs", "Still not proof: real fills and your broker\u{2019}s costs can differ.", true)
    }
    public static func costs(_ result: JSONDoc) -> String {
        guard Doc.has(result, "costs") else { return "After an assumed spread and slippage." }
        let commission = Doc.num(Doc.obj(result["costs"])["commission_per_lot_side"]) > 0
        let charged = Doc.num(result["swap_r"]) - Doc.num(result["commission_r"])
        return "After an assumed spread, slippage\(commission ? ", swap and commission" : " and swap")\(abs(charged) >= 0.005 ? " (\(r(charged)))" : ""). "
            + "Swap and commission are rough figures for the market, not your broker\u{2019}s."
    }
    public static func money(_ result: JSONDoc) -> String {
        let m = Doc.obj(result["money"]), sized = Doc.num(m["trades_sized"])
        guard sized > 0 else { return "" }
        let currency = Doc.str(m["currency"]), days = Doc.num(m["max_drawdown_days"]).rounded(), drop = Doc.num(m["max_drawdown_pct"])
        var out = "From \(grouped(Doc.num(m["start_balance"]), currency)) at \(Doc.plain((Doc.num(m["risk_pct"]) * 100).rounded() / 100))% a trade"
            + "\(Doc.isTrue(m["compounding"]) ? ", compounding" : ""): \(grouped(Doc.num(m["end_balance"]), currency)) (\(signed(Doc.num(m["return_pct"]), suffix: "%")))"
        if drop >= 0.005 {
            out += ", largest drop \u{25BC} \u{2212}\(Format.number(drop))%" + (days >= 1 ? " (up to \(Doc.plain(days)) \(days == 1 ? "day" : "days") below a high)" : "")
        }
        out += "."
        if sized >= 2 {
            func ratio(_ key: String) -> String { let v = Doc.num(m[key]); return v < 0 ? "\u{2212}\(Format.number(abs(v)))" : Format.number(v) }
            out += " Sharpe \(ratio("sharpe")) \u{00B7} Sortino \(ratio("sortino")) \u{00B7} Calmar \(ratio("calmar")) \u{00B7} SQN \(ratio("sqn"))."
        }
        return out
    }
    /// The balance after each closed trade, and how far each sits below the highest so far.
    public static func curves(_ result: JSONDoc) -> (balance: [Double], drop: [Double]) {
        let m = Doc.obj(result["money"])
        guard Doc.num(m["trades_sized"]) > 0 else { return ([], []) }
        var now = Doc.num(m["start_balance"]), peak = now
        var balance = [now], drop = [0.0]
        for t in trades(result) where Doc.str(t["outcome"]) != "open" {
            now += Doc.num(t["profit"])
            peak = max(peak, now)
            balance.append(now)
            drop.append(now - peak)
        }
        return (balance, drop)
    }
    /// The engine's findings, then the quality check's verdict last. Empty when there are none.
    public static func trust(_ result: JSONDoc) -> [String] {
        guard Doc.has(result, "robustness") else { return [] }
        let t = Doc.obj(result["robustness"]), pass = Doc.isTrue(t["passes_gate"]), why = Doc.str(t["gate_reason"])
        return Doc.words(t["words"]).filter { !$0.isEmpty } + [pass ? "\u{25CF} Would pass the quality check." : "\u{25B2} \(why.isEmpty ? "Would not pass the quality check." : why)"]
    }
    public static func dataNotes(_ result: JSONDoc) -> [String] { [Doc.str(result["data_note"]), Doc.str(result["flow_note"])].filter { !$0.isEmpty } }

    public struct Part: Identifiable {
        public var id: String, label: String, trades: String, won: String, average: String, total: String
        public var lost: Bool
        init(_ d: JSONDoc) {
            let n = Doc.num(d["trades"]), sum = Doc.num(d["total_r"])
            id = Doc.str(d["key"]); label = Doc.str(d["label"]); trades = Doc.plain(n)
            won = BacktestWords.share(Doc.num(d["wins"]), Doc.num(d["losses"]))
            average = n > 0 ? r(Doc.num(d["average_r"])) : "\u{2014}"
            total = n > 0 ? r(sum) : "\u{2014}"
            lost = n > 0 && sum < 0
        }
    }
    public static func parts(_ result: JSONDoc, _ key: String) -> [Part] {
        let all = Doc.docs(Doc.obj(result["by_session"])[key]).map(Part.init)
        return key == "days" ? all.filter { $0.trades != "0" } : all
    }
    public static func lostWords(_ result: JSONDoc) -> String {
        let lost = (parts(result, "sessions") + parts(result, "days")).filter(\.lost).map { $0.label.components(separatedBy: " (").first ?? $0.label }
        guard let last = lost.last else { return "\u{25CF} Every session made money or broke even." }
        return "\u{25B2} Lost in \(lost.count == 1 ? last : "\(lost.dropLast().joined(separator: ", ")) and \(last)")."
    }
    /// The UK hours worth keeping, seven days of 0 to 31, or nil.
    public static func hours(_ result: JSONDoc) -> [Int]? {
        let mask = RawJSON.list(Doc.obj(result["by_session"])["suggested_uk_hours"]).compactMap { RawJSON.number($0).flatMap { Int(exactly: $0) } }
        return mask.count == 7 ? mask : nil
    }

    public static func trades(_ result: JSONDoc) -> [JSONDoc] { Doc.docs(result["sample"]) }
    public static func isSell(_ trade: JSONDoc) -> Bool { Doc.str(trade["side"]).lowercased() == "sell" }
    public static func tradeTitle(_ t: JSONDoc, names: (String) -> String) -> String {
        let time = Doc.num(t["entry_time"]) > 0 ? Doc.num(t["entry_time"]) : Doc.num(t["time"])
        let who = Doc.str(t["strategy"])
        let when = time > 0 && time < 1e11 ? Format.brokerTime(Int64(time), offsetSeconds: 0, pattern: "d MMM yyyy HH:mm") + " UTC" : "\u{2014}"
        return "\(isSell(t) ? "\u{25BC} Sell" : "\u{25B2} Buy") \u{00B7} \(when)\(who.isEmpty ? "" : " \u{00B7} \(names(who))")"
    }
    public static func tradeResult(_ t: JSONDoc, currency: String) -> String {
        let cash = Doc.num(t["profit"])
        return r(Doc.num(t["r"])) + (Doc.str(t["outcome"]) == "open" ? " \u{00B7} still open" : "") + (abs(cash) >= 0.005 ? " \u{00B7} \(Format.money(cash, currency: currency))" : "")
    }
    public static func tradePrices(_ t: JSONDoc) -> String {
        ["entry", "stop", "target", "exit"].map { key in
            let v = Doc.num(t[key])
            return "\(key) \(v > 0 ? Doc.plain((v * 1e5).rounded() / 1e5) : "not set")"
        }.joined(separator: " \u{00B7} ").capitalisedFirst
    }

    /// "London: 12 trades · ▲ +3.40R" for each copy tested together.
    public static func groupLines(_ group: JSONDoc, names: (String) -> String) -> [String] {
        let peak = Doc.num(group["peak_open"])
        return Doc.docs(group["parts"]).map { p in
            let n = Doc.num(p["trades"])
            return "\(names(Doc.str(p["id"]))): \(Doc.plain(n)) \(n == 1 ? "trade" : "trades") \u{00B7} \(r(Doc.num(p["total_r"])))"
        } + ["At most \(Doc.plain(peak)) \(peak == 1 ? "trade" : "trades") open at once across the copies (limit \(Doc.plain(Doc.num(group["max_positions"]))))."]
    }

    // MARK: - what a test starts with

    public static func startBalance(_ balance: Double?) -> Double {
        guard let balance, balance.isFinite, balance > 0, balance <= 1e9 else { return 10_000 }
        return balance
    }
    /// A typed start balance ("12,500" is 12500), or why it cannot be used.
    public static func readStart(_ typed: String) -> (value: Double?, problem: String?) {
        guard let v = Double(typed.filter { $0 != "," && !$0.isWhitespace }), v.isFinite else { return (nil, "Start balance: type a number.") }
        if v <= 0 { return (nil, "Start balance: more than 0.") }
        return v > 1e9 ? (nil, "Start balance: at most 1,000,000,000.") : (v, nil)
    }
    public static func body(start: Double, compounding: Bool) -> JSONDoc { ["start_balance": RawJSON.wire(start), "compounding": compounding] }
}

extension String {
    var capitalisedFirst: String { self.prefix(1).uppercased() + String(self.dropFirst()) }
}

/// "Try a range of settings": two settings, a few values each, every pair replayed.
public enum Sweep {
    public struct Choice: Equatable, Identifiable {
        public var key: String, label: String
        public var values: [Double]
        public var id: String { key }
    }
    public static let most = 6
    public static let intro = "Replays every pair of two settings on the same candles, and says how likely the best one is luck. It can take a few minutes."

    public static func choices(_ answer: Any) -> [Choice] {
        Doc.docs(answer).map { d in
            let key = Doc.str(d["key"]), label = Doc.str(d["label"])
            return Choice(key: key, label: label.isEmpty ? key : label, values: Array(RawJSON.list(d["values"]).compactMap { RawJSON.number($0) }.prefix(most)))
        }.filter { !$0.key.isEmpty && !$0.values.isEmpty }
    }
    public static func body(_ strategy: JSONDoc, _ x: Choice, _ y: Choice, money: JSONDoc) -> JSONDoc {
        func side(_ c: Choice) -> JSONDoc { ["key": c.key, "values": c.values.prefix(most).map { RawJSON.wire($0) }] }
        return money.merging(["strategy": strategy, "symbol": StrategyBuilder.symbols(strategy).first ?? "", "bars": 1500, "x": side(x), "y": side(y)] as JSONDoc) { _, new in new }
    }
    public static func axis(_ grid: JSONDoc, _ side: String) -> [Double] { RawJSON.list(Doc.obj(grid[side])["values"]).compactMap { RawJSON.number($0) } }
    /// Cells are row by row: `y` going down, `x` going across.
    public static func cell(_ grid: JSONDoc, row: Int, column: Int) -> (text: String, why: String) {
        let across = axis(grid, "x").count, cells = Doc.docs(grid["cells"]), i = row * across + column
        guard row >= 0, column >= 0, column < across, i < cells.count else { return ("\u{2014}", "") }
        let why = Doc.str(cells[i]["invalid"])
        if !why.isEmpty || Doc.isTrue(cells[i]["invalid"]) { return ("\u{2014}", why) }
        let v = Doc.num(cells[i]["total_r"]), star = RawJSON.number(grid["best"]) == Double(i) ? "\u{2605} " : ""
        if v >= 0.05 { return ("\(star)\u{25B2} +\(Format.number(v, digits: 1))", "") }
        if v <= -0.05 { return ("\(star)\u{25BC} \u{2212}\(Format.number(-v, digits: 1))", "") }
        return ("\(star)0.0", "")
    }
}

/// A walk-forward result: chosen on earlier candles, judged on later ones it never saw.
public enum WalkForwardWords {
    public static let intro = "Chooses the strategy on earlier candles, then judges it on the latest candles it never saw. This is the test the quality gate asks for. It can take a minute or two."
    public static func lines(_ w: JSONDoc, currency: String) -> [String] {
        let pass = Doc.isTrue(w["passed"]), later = Doc.obj(w["holdout"]), before = Doc.obj(w["training"])
        func trades(_ d: JSONDoc) -> String { let n = Doc.num(d["closed"]); return n == 1 ? "1 trade" : "\(Doc.plain(n)) trades" }
        var out = [pass ? "\u{25CF} Passed the walk-forward test" : "\u{25B2} Did not pass the walk-forward test"]
        if Doc.num(later["closed"]) == 0 { out.append("On the latest candles it had not seen, it made no trades.") } else {
            let factor = RawJSON.number(later["profit_factor"]).map { ", profit factor \(Format.number($0))" } ?? ""
            out.append("On the latest candles it had not seen: \(trades(later)), \(Doc.plain(Doc.num(later["wins"]))) won, \(Format.money(Doc.num(later["net"]), currency: currency))\(factor).")
        }
        if Doc.num(before["closed"]) > 0 { out.append("Earlier candles, where it was chosen: \(trades(before)), \(Format.money(Doc.num(before["net"]), currency: currency)).") }
        let why = Doc.str(w["reason"]).trimmingCharacters(in: .whitespaces)
        if !pass, !why.isEmpty { out.append("Why: \(why.capitalisedFirst)\(why.hasSuffix(".") ? "" : ".")") }
        out.append(pass ? "The quality gate will let it trade on its own while this result is recent."
            : "The quality gate will keep it on alert only: it can tell you about a setup but will not place trades itself.")
        return out
    }
}
