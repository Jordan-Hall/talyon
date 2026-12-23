import Foundation

/// One closed trade on History: from the account (with its journal entry once
/// there is one), one the journal holds that this device does not, or one logged by hand.
public struct LedgerRow: Equatable, Identifiable {
    public enum Kind { case account, synced, logged }
    public var kind: Kind
    public var trade: ClosedTrade
    public var entry: JournalEntry?

    /// Unique across kinds: a journal id may equal a position id.
    public var id: String { kind == .account ? "t:\(trade.positionId)" : "h:\(entry?.id ?? 0)" }
    public var net: Double { trade.net }
    public var closeMs: Int64 { kind == .account ? trade.closeTime * 1000 : entry?.closedMs ?? trade.closeTime * 1000 }
    /// Whether it moved the account's balance. A trade logged by hand never did.
    public var onAccount: Bool { kind != .logged }
    public var account: Int64? { entry?.account }
    public var tags: [String] { entry?.tags ?? [] }
    /// The first written line of the member's notes.
    public var note: String {
        (entry?.notes ?? "").split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.first { !$0.isEmpty } ?? ""
    }
}

public struct LedgerDay: Equatable, Identifiable {
    public var day: Int64
    public var rows: [LedgerRow]
    public var id: Int64 { day }
    /// The broker's day, as a date at midnight in GMT.
    public var date: Date { Date(timeIntervalSince1970: Double(day) * 86_400) }
}

/// History and the journal as one list (android ui/ClosedTradeLedger.kt). The
/// account is the source of truth, and no trade is ever listed twice.
public enum TradeLedger {
    public static let logged = "Journal entries"

    /// Rows closed from `fromMs` up to `toMs`, newest first. `login` is the
    /// account's, nil on paper; `everyAccount` lets other accounts' entries in.
    public static func merge(_ trades: [ClosedTrade], login: Int64?, entries: [JournalEntry], fromMs: Int64, toMs: Int64, everyAccount: Bool = false) -> [LedgerRow] {
        func inside(_ ms: Int64?) -> Bool { ms.map { $0 >= fromMs && $0 < toMs } ?? false }
        var seen = Set<Int64>()
        let each = entries.filter { seen.insert($0.id).inserted }
        var mine: [Int64: JournalEntry] = [:]
        if let login { for e in each where !e.manual && e.account == login { if let t = e.ticket { mine[t] = e } } }
        // Matched against every trade, not only those shown, so an entry never stands beside its own trade.
        let held = Set(trades.map(\.positionId))
        var rows = trades.filter { inside($0.closeTime * 1000) }.map { LedgerRow(kind: .account, trade: $0, entry: mine[$0.positionId]) }
        for e in each where inside(e.closedMs) {
            let here = everyAccount || login == nil || e.account == login
            if e.manual {
                if here || e.account == nil { rows.append(LedgerRow(kind: .logged, trade: e.asTrade, entry: e)) }
            } else if here, !(login != nil && e.account == login && e.ticket.map { held.contains($0) } == true) {
                rows.append(LedgerRow(kind: .synced, trade: e.asTrade, entry: e))
            }
        }
        return rows.sorted { $0.closeMs != $1.closeMs ? $0.closeMs > $1.closeMs : $0.id < $1.id }
    }

    /// The filter's name for where it came from.
    public static func source(_ r: LedgerRow, _ channels: [ChannelRef]) -> String {
        if r.kind == .logged { return logged }
        if r.kind == .account { return r.trade.source(channels: channels).rawValue }
        switch (r.entry?.origin ?? "").trimmingCharacters(in: .whitespaces).lowercased() {
        case "auto": return TradeSource.auto.rawValue
        case "manual": return TradeSource.manual.rawValue
        case "": return TradeOrigin.sourceOf(r.trade.openComment, channels: channels).rawValue
        default: return TradeSource.signals.rawValue
        }
    }
    public static func channel(_ r: LedgerRow, _ channels: [ChannelRef]) -> String? {
        if r.kind == .logged { return nil }
        if r.kind == .synced, let origin = r.entry?.origin.trimmingCharacters(in: .whitespaces), !origin.isEmpty, !["auto", "manual"].contains(origin.lowercased()) { return origin }
        return r.trade.channel(channels)?.name
    }

    /// The net for each currency: money in different currencies is never added together.
    public static func totals(_ rows: [LedgerRow], currency: (LedgerRow) -> String) -> [(currency: String, net: Double)] {
        Dictionary(grouping: rows) { currency($0).uppercased() }.map { (currency: $0.key, net: $0.value.reduce(0) { $0 + $1.net }) }.sorted { $0.currency < $1.currency }
    }
    public static func words(_ totals: [(currency: String, net: Double)]) -> String {
        totals.isEmpty ? Format.signed(0) : totals.map { Format.money($0.net, currency: $0.currency) }.joined(separator: ", ")
    }

    /// "12 trades, 7 won, 4 lost, 1 even"
    public static func counts(_ rows: [LedgerRow]) -> String {
        guard !rows.isEmpty else { return "No closed trades" }
        let won = rows.filter { $0.net > 0 }.count, lost = rows.filter { $0.net < 0 }.count, even = rows.count - won - lost
        return "\(rows.count == 1 ? "1 trade" : "\(rows.count) trades"), \(won) won, \(lost) lost" + (even > 0 ? ", \(even) even" : "")
    }

    /// `rows`' share of what the account was worth before the period. Nil when
    /// any row never touched this account, or that worth is not known.
    public static func percent(_ rows: [LedgerRow], all: [LedgerRow], balance: Double, equity: Double, floating: Double, login: Int64?) -> Double? {
        func other(_ r: LedgerRow) -> Bool { login != nil && r.account != nil && r.account != login }
        guard !rows.contains(where: { !$0.onAccount || other($0) }) else { return nil }
        let settled = equity > 0 ? equity - floating : balance
        let opening = settled - all.filter { $0.onAccount && !other($0) }.reduce(0) { $0 + $1.net }
        guard opening.isFinite, opening > 0 else { return nil }
        return rows.reduce(0) { $0 + $1.net } / opening * 100
    }

    /// The balance after each of the account's own trades, walking back from `balance` now. `rows` newest first.
    public static func balances(_ rows: [LedgerRow], balance: Double, login: Int64?) -> [String: Double] {
        var out: [String: Double] = [:], now = balance
        for r in rows where r.onAccount && (login == nil || r.account == nil || r.account == login) { out[r.id] = now; now -= r.net }
        return out
    }

    public static func days(_ rows: [LedgerRow], offsetSeconds: Int64) -> [LedgerDay] {
        Dictionary(grouping: rows) { (serverDayStart($0.closeMs / 1000, offsetSeconds: offsetSeconds) + offsetSeconds) / 86_400 }
            .map { LedgerDay(day: $0.key, rows: $0.value) }.sorted { $0.day > $1.day }
    }

    /// Tags in use, most used first.
    public static func tags(_ rows: [LedgerRow]) -> [String] {
        var count: [String: (name: String, n: Int)] = [:]
        for tag in rows.flatMap(\.tags) { count[tag.lowercased(), default: (name: tag, n: 0)].n += 1 }
        return count.values.sorted { $0.n != $1.n ? $0.n > $1.n : $0.name < $1.name }.map(\.name)
    }

    /// The trade's facts in the order they are read, two to a line.
    public static func facts(_ r: LedgerRow, digits: Int, offsetSeconds: Int64, balanceAfter: Double?, deals: Int) -> [(label: String, value: String)] {
        let t = r.trade
        func price(_ v: Double) -> String { v > 0 ? Format.number(v, digits: digits) : "Not known" }
        func when(_ s: Int64) -> String { Format.brokerTime(s, offsetSeconds: offsetSeconds, pattern: "d MMM, HH:mm") }
        var out: [(label: String, value: String)] = [("Entry", price(t.entry)), ("Exit", price(t.exit)), ("Opened", when(t.openTime)), ("Closed", when(t.closeTime)),
                                                     ("Size", t.volume > 0 ? "\(Format.volume(t.volume)) lots" : "Not known")]
        if r.kind == .account {
            out.append(("Closed by", t.closeReason.isEmpty ? "By hand or other" : t.closeWords + (t.closeLevel.map { " at \(Format.number($0, digits: digits))" } ?? "")))
            if abs(t.swap) >= 0.005 || abs(t.commission) >= 0.005 { out.append(("Before costs", Format.signed(t.profit))) }
            if abs(t.swap) >= 0.005 { out.append(("Swap", Format.signed(t.swap))) }
            if abs(t.commission) >= 0.005 { out.append(("Commission", Format.signed(t.commission))) }
        } else {
            if let stop = r.entry?.stop { out.append(("Stop", price(stop))) }
            if let target = r.entry?.target { out.append(("Target", price(target))) }
        }
        out.append(("Net", Format.signed(t.net)))
        if let balanceAfter { out.append(("Balance after", Format.number(balanceAfter))) }
        if t.positionId > 0 { out.append(("Ticket", "#\(t.positionId)")) }
        if !t.openComment.isEmpty { out.append(("Opened by", t.openComment)) }
        if deals > 2 { out.append(("Deals", "\(deals), layered")) }
        return out
    }

    public static func csv(_ rows: [LedgerRow], offsetSeconds: Int64, source: (LedgerRow) -> String) -> String {
        // Quoted, and a leading sign is kept as text so that a spreadsheet never runs a comment as a formula.
        func safe(_ text: String) -> String {
            let plain = ["=", "+", "-", "@"].contains(String(text.prefix(1))) ? "'\(text)" : text
            return "\"\(plain.replacingOccurrences(of: "\"", with: "\"\""))\""
        }
        func when(_ s: Int64) -> String { Format.brokerTime(s, offsetSeconds: offsetSeconds, pattern: "yyyy-MM-dd HH:mm") }
        return "position,symbol,side,open_time,close_time,entry,exit,volume,profit,swap,commission,net,source\n" + rows.map { (r: LedgerRow) -> String in
            let t = r.trade
            let cells: [String] = [r.kind == .logged ? "" : String(t.positionId), safe(t.symbol), t.side, when(t.openTime), when(t.closeTime), "\(t.entry)", "\(t.exit)", "\(t.volume)",
                    "\(t.profit)", "\(t.swap)", "\(t.commission)", "\(t.net)", safe(source(r))]
            return cells.joined(separator: ",")
        }.joined(separator: "\n") + "\n"
    }
}

/// The dates History shows.
public enum HistoryPeriod: String, CaseIterable, Identifiable {
    case today, week, month, year, dates
    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .today: return "Today"
        case .week: return "Week"
        case .month: return "Month"
        case .year: return "Year"
        case .dates: return "Dates"
        }
    }
    /// From and to in seconds. A day is the broker's own; picked dates are whole days, the last one included.
    public func window(now: Int64, offsetSeconds: Int64, from: Date, to: Date, calendar: Calendar = .current) -> (from: Int64, to: Int64) {
        let today = serverDayStart(now, offsetSeconds: offsetSeconds)
        switch self {
        case .today: return (today, now + 60)
        case .week: return (today - 6 * 86_400, now + 60)
        case .month: return (today - 29 * 86_400, now + 60)
        case .year: return (today - 364 * 86_400, now + 60)
        case .dates:
            func midnight(_ d: Date) -> Int64 {
                var gmt = Calendar(identifier: .gregorian)
                gmt.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
                let parts = calendar.dateComponents([.year, .month, .day], from: d)
                return Int64((gmt.date(from: parts) ?? d).timeIntervalSince1970) - offsetSeconds
            }
            let a = midnight(from), b = midnight(to)
            return (min(a, b), max(a, b) + 86_400)
        }
    }
}
