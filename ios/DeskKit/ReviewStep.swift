import Foundation

/// The parts of a trade in the order they happen: each one is a place to jump to in its replay.
public enum ReviewStep: Int, CaseIterable, Comparable, Identifiable {
    case before, entry, exit, after
    public var id: Int { rawValue }
    public static func < (a: ReviewStep, b: ReviewStep) -> Bool { a.rawValue < b.rawValue }
    public var label: String {
        switch self {
        case .before: return "Before"
        case .entry: return "Entry"
        case .exit: return "Exit"
        case .after: return "After"
        }
    }

    /// How many candles are shown there. Before stops one short of the entry.
    public func shown(entry: Int, exit: Int?, total: Int) -> Int {
        switch self {
        case .before: return max(1, entry)
        case .entry: return entry + 1
        case .exit: return (exit ?? entry) + 1
        case .after: return total
        }
    }

    /// The parts this trade has: one still open has no exit, and one that closed on the last candle has nothing after it.
    public static func parts(entry: Int, exit: Int?, total: Int) -> [ReviewStep] {
        allCases.filter { step in
            switch step {
            case .before: return entry > 0
            case .entry: return true
            case .exit: return exit != nil
            case .after: return exit.map { $0 + 1 < total } ?? false
            }
        }
    }

    public static func at(_ shown: Int, entry: Int, exit: Int?) -> ReviewStep {
        let last = shown - 1
        if last < entry { return .before }
        guard let exit, last >= exit else { return .entry }
        return last == exit ? .exit : .after
    }

    /// Where the replay is, in words.
    public static func words(_ shown: Int, entry: Int?, exit: Int?) -> String {
        guard let entry else { return "The entry is outside these candles" }
        let last = shown - 1
        func candles(_ n: Int) -> String { n == 1 ? "1 candle" : "\(n) candles" }
        if last < entry { return "\(candles(entry - last)) before the entry" }
        if last == entry { return exit == entry ? "Entered and closed" : "Entry" }
        guard let exit, last >= exit else { return "\(candles(last - entry)) into the trade" }
        return last == exit ? "Closed" : "\(candles(last - exit)) after the close"
    }

    public static let legend = "\u{25B2} and \u{25BC} mark the deals: \u{25B2} is a buy and \u{25BC} is a sell.\n\n"
        + "Part is where some of the trade was closed, and Exit is where the last of it was.\n\n"
        + "The dot marked Signal is when the channel\u{2019}s message came.\n\n"
        + "Stop and Target are drawn only when the trade closed at one, because the broker keeps no record of the others.\n\n"
        + "Liquidity: equal highs or lows, where stops gather. Swept: price went through them and came back.\n\n"
        + "Support and resistance: the nearest levels price had turned at.\n\n"
        + "CHoCH: the first break against the trend. BOS: a break with it. OB: an order block.\n\n"
        + "Each of these appears on the candle it became known, never earlier. The menu adds every swing, break and order block.\n\n"
        + "Nothing here can place, change or close an order."
}

/// Decimals for a price whose market the broker has not described: read from the price itself.
public enum PriceDigits {
    public static func of(_ price: Double) -> Int {
        guard price.isFinite, let dot = "\(price)".firstIndex(of: ".") else { return 2 }
        return min(5, max(2, "\(price)"[dot...].count - 1))
    }
}

public enum HeldWords {
    /// "35m", "6h 3m", "2d 4h"; "" when it is not known. Times are in seconds.
    public static func between(_ open: Int64, _ close: Int64) -> String {
        guard close > open, open > 0 else { return "" }
        let mins = (close - open) / 60
        if mins < 60 { return "\(max(1, mins))m" }
        if mins < 1440 { return mins % 60 == 0 ? "\(mins / 60)h" : "\(mins / 60)h \(mins % 60)m" }
        return "\(mins / 1440)d \(mins % 1440 / 60)h"
    }
}
