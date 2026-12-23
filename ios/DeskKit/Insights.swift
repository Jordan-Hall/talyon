import Foundation

/// How far trades ran for and against before they closed.
public struct Excursion: Equatable {
    public var trades: Int
    public var against, best, captured, left: Double
    public init(_ d: JSONDoc) {
        let e = Doc.obj(d["excursion"])
        trades = RawJSON.list(e["rows"]).count
        against = Doc.num(e["avg_mae_r"]); best = Doc.num(e["avg_mfe_r"]); captured = Doc.num(e["avg_capture_pct"]); left = Doc.num(e["winners_avg_left_pips"])
    }
}

/// Results by session, weekday or hour.
public struct ResultCell: Identifiable, Equatable {
    public var id: String
    public var trades, wins: Int
    public var winRate, net: Double
    public init(_ d: JSONDoc) {
        id = Doc.str(d["key"]); trades = Int(Doc.num(d["trades"])); wins = Int(Doc.num(d["wins"])); winRate = Doc.num(d["win_rate_pct"]); net = Doc.num(d["net_pnl"])
    }
    public var words: String { "\(trades) trade\(trades == 1 ? "" : "s"), \(Format.number(winRate, digits: 0))% won" }
}

public struct ResultMap: Equatable {
    public var sessions, days, hours: [ResultCell]
    public var losingHours: [Int]
    public init(_ d: JSONDoc) {
        let h = Doc.obj(d["heatmap"])
        func cells(_ key: String) -> [ResultCell] { Doc.docs(h[key]).map(ResultCell.init).filter { $0.trades > 0 } }
        sessions = cells("by_session"); days = cells("by_weekday"); hours = cells("by_utc_hour")
        losingHours = RawJSON.list(h["losing_utc_hours"]).compactMap { RawJSON.number($0).map { Int($0) } }
    }
    public var losingWords: String? {
        losingHours.isEmpty ? nil : "Hours that lost money (UTC): " + losingHours.map { String(format: "%02d:00", $0) }.joined(separator: ", ") + "."
    }
}

/// One market on one timeframe, as the engine reads it.
public struct ScanCell: Identifiable, Equatable {
    public var id: String
    public var symbol, timeframe, bias, summary: String
    public var rsi: Double?
    public init(_ d: JSONDoc) {
        symbol = Doc.str(d["symbol"]); timeframe = Doc.str(d["timeframe"]); bias = Doc.str(d["bias"]); summary = Doc.str(d["summary"]); rsi = RawJSON.number(d["rsi"])
        id = "\(symbol)|\(timeframe)"
    }
    /// The way it leans, with a shape as well as a word.
    public var lean: String {
        let b = bias.lowercased()
        if b.contains("bull") || b.contains("buy") || b == "up" { return "\u{25B2} Up" }
        if b.contains("bear") || b.contains("sell") || b == "down" { return "\u{25BC} Down" }
        return "\u{25CF} Flat"
    }
}

/// How well orders are filled on one market.
public struct FillQuality: Identifiable, Equatable {
    public var id: String
    public var orders, filled: Int
    public var refusedPct, medianMs, slowMs, slipPips, slipCash, betterPct: Double
    public init(_ d: JSONDoc) {
        id = [Doc.str(d["symbol"]), Doc.str(d["broker"])].filter { !$0.isEmpty }.joined(separator: ", ")
        orders = Int(Doc.num(d["total_orders"])); filled = Int(Doc.num(d["filled_orders"])); refusedPct = Doc.num(d["reject_rate_pct"])
        medianMs = Doc.num(d["median_fill_ms"]); slowMs = Doc.num(d["p95_fill_ms"]); slipPips = Doc.num(d["avg_slippage_pips"]); slipCash = Doc.num(d["total_slippage_cash"]); betterPct = Doc.num(d["positive_slippage_pct"])
    }
    public var lines: [String] {
        ["\(filled) of \(orders) orders filled, \(Format.number(refusedPct, digits: 1))% refused",
         "Usual fill \(Format.number(medianMs, digits: 0)) ms, slow fills \(Format.number(slowMs, digits: 0)) ms",
         "Average slippage \(Format.number(slipPips, digits: 1)) pips; \(Format.number(betterPct, digits: 0))% filled at a better price"]
    }
}

extension DeskClient {
    public func excursion(days: Int) async throws -> Excursion { Excursion(try RawJSON.object(try await call(request("/analytics/excursion?days=\(days)")))) }
    public func resultMap(days: Int) async throws -> ResultMap { ResultMap(try RawJSON.object(try await call(request("/analytics/heatmap?days=\(days)")))) }
    public func scan(_ symbols: [String]) async throws -> [ScanCell] {
        let query = symbols.isEmpty ? "" : "?symbols=" + Self.part(symbols.joined(separator: ","))
        return Doc.docs(try RawJSON.object(try await call(request("/scanner/matrix\(query)")))["cells"]).map(ScanCell.init)
    }
    public func fillQuality() async throws -> [FillQuality] {
        Doc.docs(try RawJSON.object(try await call(request("/diagnostics/execution-quality")))["scorecards"]).map(FillQuality.init)
    }
}
