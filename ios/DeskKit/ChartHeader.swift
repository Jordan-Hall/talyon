import Foundation

// The chart's one toolbar row, and what is said on it.

/// The toolbar's icons that move into the More menu when the row is too narrow.
public enum ChartHeaderIcon: String, CaseIterable {
    case studies, draw, order
}

/// How the row shares its width. The market and the timeframe always keep
/// their place; the icons fill what is left, and placing an order leaves last.
public struct ChartHeaderPlan: Equatable {
    public static let icon = 44.0, edge = 4.0, market = 84.0, timeframe = 62.0
    static let leaving: [ChartHeaderIcon] = [.draw, .studies, .order]

    public var shown: [ChartHeaderIcon]
    /// The ones the More menu holds instead.
    public var moved: [ChartHeaderIcon]

    /// `width` 0 means it has not been measured yet: then all are shown.
    public init(width: Double, menu: Bool, wanted: [ChartHeaderIcon]) {
        let left = width - Self.edge * 2 - Self.icon * (menu ? 2 : 1) - Self.market - Self.timeframe
        let room = width <= 0 ? wanted.count : max(0, Int(left / Self.icon))
        let out = Self.leaving.filter { wanted.contains($0) }.prefix(max(0, wanted.count - room))
        shown = wanted.filter { !out.contains($0) }
        moved = wanted.filter { out.contains($0) }
    }
}

/// The account in use, in one short line under the market. A shape and a word, never colour alone.
public enum AccountCaption {
    public static func short(name: String, any: Bool, paper: Bool, connected: Bool, armed: Bool) -> String {
        guard any else { return "\u{25CB} Add one" }
        guard connected else { return "\u{25C6} Not connected" }
        if paper { return "\u{25A2} \(name)" }
        return "\(armed ? "\u{25CF}" : "\u{25CB}") \(name)"
    }
    public static func spoken(name: String, any: Bool, paper: Bool, connected: Bool, armed: Bool) -> String {
        guard any else { return "No account yet" }
        return "Account \(name), \(!connected ? "not connected" : paper ? "paper, pretend money" : armed ? "armed" : "disarmed")"
    }
}

/// How long the candle being made has left.
public enum CandleClock {
    public static func left(open: Int64, seconds: Int64, nowMs: Int64) -> Int64? {
        guard open > 0, seconds > 0, nowMs > 0 else { return nil }
        return min(max(open + seconds - nowMs / 1000, 0), seconds)
    }
    /// "4:09", "1:04:09" or "2d 3h".
    public static func words(_ seconds: Int64) -> String {
        let s = max(0, seconds)
        if s >= 86_400 { return "\(s / 86_400)d \(s % 86_400 / 3600)h" }
        if s >= 3600 { return String(format: "%lld:%02lld:%02lld", s / 3600, s % 3600 / 60, s % 60) }
        return String(format: "%lld:%02lld", s / 60, s % 60)
    }
}

/// The timeframes a member keeps at the top, in their own order. Another
/// app's timeframes this one does not offer are kept, never shown.
public enum FavouriteFrames {
    public static let usual = ["M15", "H1", "H4"]

    public static func shown(_ list: [String], offered: [String]) -> [String] { list.filter { offered.contains($0) } }

    public static func toggled(_ list: [String], _ frame: String) -> [String] {
        list.contains(frame) ? list.filter { $0 != frame } : list + [frame]
    }

    /// One place earlier (-1) or later (+1) among the ones on show.
    public static func moved(_ list: [String], _ frame: String, by: Int, offered: [String]) -> [String] {
        let seen = shown(list, offered: offered)
        guard let at = seen.firstIndex(of: frame), seen.indices.contains(at + by),
              let a = list.firstIndex(of: frame), let b = list.firstIndex(of: seen[at + by]) else { return list }
        var next = list
        next.swapAt(a, b)
        return next
    }
}
