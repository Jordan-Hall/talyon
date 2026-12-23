import Foundation

/// The desk's three states of health, the way a cockpit annunciator reads.
/// Each has its own shape as well as its own colour (a dot, a triangle, a
/// diamond), so none of them depends on telling two hues apart. Ordered from
/// least to most severe.
public enum StatusTone: Int, Comparable, CaseIterable {
    case ok, caution, alarm

    public static func < (a: StatusTone, b: StatusTone) -> Bool { a.rawValue < b.rawValue }

    /// ● ▲ ◆, from the tokens.
    public var glyph: String {
        switch self {
        case .ok: return Tokens.Glyph.ok
        case .caution: return Tokens.Glyph.caution
        case .alarm: return Tokens.Glyph.alarm
        }
    }
}

/// One thing the owner should know about the desk right now. With a
/// `closeKey` it can be closed, and stays closed until the key changes.
public struct DeskIssue: Equatable {
    public var tone: StatusTone
    public var title: String
    public var detail: String

    public var closeKey: String?
    /// Put right on Accounts, where accounts connect and arm.
    public var opensAccounts: Bool

    public init(_ tone: StatusTone, _ title: String, _ detail: String, closeKey: String? = nil, opensAccounts: Bool = false) {
        self.closeKey = closeKey
        self.opensAccounts = opensAccounts
        self.tone = tone
        self.title = title
        self.detail = detail
    }
}

/// A price on a held market older than this is worth saying out loud.
public let quoteStaleMs: Int64 = 120_000

/// Everything wrong with the desk, worst first. A port of the Android app's
/// `deskIssues` (and its tests): this list decides whether the strip at the
/// top of every screen is quiet, caution or alarm.
///
/// `label` turns a broker symbol into the word the owner uses ("Gold").
public func deskIssues(hasEngine: Bool, connected: Bool, state: CoreState?, quotes: [String: CoreTick],
                       nowMs: Int64, label: (String) -> String = { $0 }) -> [DeskIssue] {
    if !hasEngine {
        return [DeskIssue(.alarm, "No account connected", "Nothing is watching your account. \(DeviceWords.press) to connect one.", opensAccounts: true)]
    }
    guard let state else {
        return [DeskIssue(.alarm, "Connecting to your account", "No account data yet. \(DeviceWords.press) to see what it is waiting for.", opensAccounts: true)]
    }
    var out: [DeskIssue] = []
    let engine = state.engine
    if !connected {
        out.append(DeskIssue(.alarm, "Account not answering", "These are the last values it sent. Trade changes wait until it reconnects."))
    }
    if !engine.transportUp {
        out.append(DeskIssue(.alarm, "Broker link down",
                             "Orders cannot reach MT5. The app keeps retrying; stops already at the broker still hold.", opensAccounts: true))
    }
    if let notice = engine.transportNotice, !notice.isEmpty {
        // The desk went back to the connection it was on; never silently.
        out.append(DeskIssue(.caution, "Connection change undone", notice))
    }
    if !engine.uncertain.isEmpty {
        let n = engine.uncertain.count
        out.append(DeskIssue(.caution, "\(n) command\(n == 1 ? "" : "s") not confirmed",
                             "The broker has not said whether \(n == 1 ? "it" : "they") went through. Check the trade before sending it again."))
    }
    // Before any missing stop: it is about every trade, and a missing stop is only about one.
    if !engine.armed {
        if !state.positions.isEmpty || !state.orders.isEmpty {
            out.append(DeskIssue(.caution, "Disarmed with trades open",
                                 "Breakeven, trailing and take-profit steps are paused. Stops at the broker still hold. \(DeviceWords.press) to arm.", opensAccounts: true))
        } else {
            out.append(DeskIssue(.ok, "Disarmed \u{00B7} nothing trades on its own", "\(DeviceWords.press) to arm.", opensAccounts: true))
        }
    }
    for p in state.positions where p.sl <= 0 {
        out.append(DeskIssue(.caution, "No stop on \(label(p.symbol)) #\(p.ticket)",
                             "Nothing at the broker limits this loss. You can set one on Trades."))
    }
    // Prices only matter where there is money on them.
    var exposed: [String] = []
    for symbol in state.positions.map(\.symbol) + state.orders.map(\.symbol) where !exposed.contains(symbol) {
        exposed.append(symbol)
    }
    var closed: [(name: String, opens: Date)] = []
    for symbol in exposed {
        let quote = quotes[symbol] ?? state.quotes[symbol]
        let fresh = quote.map { $0.timeMs > 0 && nowMs - $0.timeMs <= quoteStaleMs } ?? false
        // Two minutes after the open for the first price to arrive.
        if !fresh, let opens = MarketHours.reopensAt(symbol, nowMs) ?? MarketHours.reopensAt(symbol, nowMs - quoteStaleMs) {
            closed.append((label(symbol), opens))
        } else if let quote, quote.timeMs > 0 {
            let ageMs = nowMs - quote.timeMs
            if ageMs > quoteStaleMs {
                out.append(DeskIssue(.caution, "\(label(symbol)) price \(ageText(ageMs)) old",
                                     "No new price has arrived. Breakeven and trailing wait for one; stops at the broker still hold.",
                                     closeKey: "old:\(symbol):\(quote.timeMs)"))
            }
        } else {
            out.append(DeskIssue(.caution, "No \(label(symbol)) price",
                                 "You hold \(label(symbol)) but no quote has arrived. Stops at the broker still hold.",
                                 closeKey: "none:\(symbol)"))
        }
    }
    if let opens = closed.map(\.opens).min() {
        var names: [String] = []
        for market in closed where !names.contains(market.name) { names.append(market.name) }
        let list = names.joined(separator: ", ")
        out.append(DeskIssue(.ok, "\(list) closed until \(MarketHours.clock(opens, nowMs))",
                             "Your broker stops still hold.",
                             closeKey: "closed:\(list):\(Int64(opens.timeIntervalSince1970))"))
    }
    // Worst first. Swift's sort is not stable, so equal tones keep the order
    // they were raised in explicitly.
    return out.enumerated()
        .sorted { a, b in a.element.tone != b.element.tone ? a.element.tone > b.element.tone : a.offset < b.offset }
        .map(\.element)
}

/// The all-clear line, when `deskIssues` has nothing to say.
public func deskAllClear(_ state: CoreState?) -> String {
    let staleMs: Int64? = state?.engine.staleMs
    let latency = staleMs.map { " · \($0) ms" } ?? ""
    return "Armed · broker link up\(latency) · prices live"
}

/// "45s", "14 min", "3 h", "2 days".
public func ageText(_ ms: Int64) -> String {
    let s = ms / 1000
    if s < 90 { return "\(s)s" }
    if s < 90 * 60 { return "\(s / 60) min" }
    if s < 48 * 3600 { return "\(s / 3600) h" }
    return "\(s / 86_400) days"
}

/// The word the owner uses for a market: the desk shows three, and "Gold"
/// reads faster than "XAUUSD" in a sentence. Anything else keeps its symbol.
public func marketName(_ symbol: String) -> String {
    let s = symbol.uppercased()
    if s.hasPrefix("XAU") || s.hasPrefix("GOLD") { return "Gold" }
    if s.hasPrefix("BTC") { return "Bitcoin" }
    if s.hasPrefix("DXY") || s.hasPrefix("USDX") { return "Dollar index" }
    return symbol
}
