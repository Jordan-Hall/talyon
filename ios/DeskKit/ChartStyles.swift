import CoreGraphics
import Foundation

/// How the candles are drawn, by the name every app saves
/// (web/src/chart/chart-math.ts).
public enum ChartStyle: String, CaseIterable {
    case candles, hollow, heikin_ashi, bars, line, area, renko, range, tpo

    /// The ones to choose from. This app always leaves a rising candle hollow,
    /// so that is the same as "candles" here.
    public static let offered: [ChartStyle] = allCases.filter { $0 != .hollow }

    public var label: String {
        switch self {
        case .candles, .hollow: return "Candles"
        case .heikin_ashi: return "Heikin Ashi"
        case .bars: return "Bars"
        case .line: return "Line"
        case .area: return "Area"
        case .renko: return "Renko"
        case .range: return "Range bars"
        case .tpo: return "Time at price (TPO)"
        }
    }
    public var about: String {
        switch self {
        case .candles, .hollow: return "Hollow when the price rose, filled when it fell"
        case .heikin_ashi: return "Averaged candles. Their prices are not the market\u{2019}s own"
        case .bars: return "Open on the left, close on the right"
        case .line: return "The closing prices"
        case .area: return "The closing prices, shaded underneath"
        case .renko: return "A brick for each step in price, whatever the time"
        case .range: return "Each bar covers the same distance"
        case .tpo: return "How long the price stayed at each level"
        }
    }
    public var isLine: Bool { self == .line || self == .area }
    /// Its bars do not line up one for one with the candles.
    public var regroups: Bool { self == .renko || self == .range }

    /// The bars this style draws.
    public func drawn(_ bars: [CoreBar]) -> [CoreBar] {
        switch self {
        case .heikin_ashi: return ChartStyle.heikinAshi(bars)
        case .renko: return ChartStyle.renko(bars)
        case .range: return ChartStyle.rangeBars(bars)
        default: return bars
        }
    }

    public static func heikinAshi(_ bars: [CoreBar]) -> [CoreBar] {
        guard let first = bars.first else { return [] }
        var open = (first.open + first.close) / 2, close = 0.0
        return bars.enumerated().map { i, b in
            let now = (b.open + b.high + b.low + b.close) / 4
            if i > 0 { open = (open + close) / 2 }
            close = now
            return CoreBar(time: b.time, open: open, high: max(b.high, open, now), low: min(b.low, open, now), close: now, volume: b.volume)
        }
    }

    /// Three quarters of the middle range of the last hundred candles.
    static func brick(_ bars: [CoreBar]) -> Double {
        let ranges = bars.suffix(100).map { max(0, $0.high - $0.low) }.sorted()
        return max(1e-6, (ranges.isEmpty ? 1 : ranges[ranges.count / 2]) * 0.75)
    }

    public static func renko(_ bars: [CoreBar], brick size: Double = 0) -> [CoreBar] {
        guard let first = bars.first else { return [] }
        let brick = size > 0 && size.isFinite ? size : ChartStyle.brick(bars)
        var out: [CoreBar] = [], level = (first.close / brick).rounded(.down) * brick
        for b in bars {
            var most = 0
            while b.close >= level + brick, most < 200 {
                out.append(CoreBar(time: b.time, open: level, high: level + brick, low: level, close: level + brick, volume: b.volume))
                level += brick; most += 1
            }
            while b.close <= level - brick, most < 200 {
                out.append(CoreBar(time: b.time, open: level, high: level, low: level - brick, close: level - brick, volume: b.volume))
                level -= brick; most += 1
            }
        }
        return out
    }

    public static func rangeBars(_ bars: [CoreBar], span size: Double = 0) -> [CoreBar] {
        guard let first = bars.first, let last = bars.last else { return [] }
        let span = size > 0 && size.isFinite ? size : ChartStyle.brick(bars) * 1.5
        var out: [CoreBar] = []
        var now = CoreBar(time: first.time, open: first.open, high: first.high, low: first.low, close: first.close, volume: 0)
        for b in bars {
            now.high = max(now.high, b.high); now.low = min(now.low, b.low); now.volume += b.volume
            if now.high - now.low >= span {
                now.close = b.close
                out.append(now)
                now = CoreBar(time: b.time, open: b.close, high: b.close, low: b.close, close: b.close, volume: 0)
            }
        }
        if out.isEmpty || now.high > now.low { now.close = last.close; out.append(now) }
        return out
    }
}

/// How prices are spread up the side, by the name every app saves.
public enum ScaleMode: String, CaseIterable {
    case linear, log, percent, indexed100, inverted

    public var label: String {
        switch self {
        case .linear: return "Normal"
        case .log: return "Logarithmic"
        case .percent: return "Percent"
        case .indexed100: return "From 100"
        case .inverted: return "Upside down"
        }
    }

    /// What the axis says at a price. `base` is the first close on screen.
    public func words(_ price: Double, base: Double, digits: Int) -> String {
        let from = abs(base) > 1e-12 ? base : 1
        switch self {
        case .percent: return Format.signed((price - from) / from * 100) + "%"
        case .indexed100: return Format.number(price / from * 100, digits: 2)
        default: return Format.price(price, digits: digits)
        }
    }
}

/// How long the price stayed at each level (web/src/chart/orderflow-calc.ts).
public struct TimeAtPrice: Equatable {
    public struct Level: Equatable { public var price: Double, count: Int, letters: String }
    /// The level with the most, and the edges of the part that holds 70% of them.
    public var most: Double, high: Double, low: Double
    /// The range of the first two candles.
    public var firstHigh: Double, firstLow: Double
    public var levels: [Level]
    public var step: Double
    public var widest: Int { levels.map(\.count).max() ?? 0 }

    /// A round price step for a market that moves this much in a candle.
    public static func step(_ bars: [CoreBar], parts: Int = 6) -> Double {
        guard !bars.isEmpty else { return 0.5 }
        let recent = bars.suffix(40)
        let usual = recent.reduce(0) { $0 + max(0, $1.high - $1.low) } / Double(recent.count)
        let raw = max(1e-5, usual / Double(max(3, parts)))
        let size = pow(10, floor(log10(raw))), norm = raw / size
        return (norm <= 1.2 ? 1 : norm <= 2.5 ? 2 : norm <= 6 ? 5 : 10) * size
    }

    public static func of(_ all: [CoreBar], step given: Double = 0) -> TimeAtPrice? {
        let bars = Array(all.suffix(48))
        guard !bars.isEmpty else { return nil }
        let tick = given > 0 ? given : step(all, parts: 4)
        let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz")
        var at: [Int: String] = [:]
        for (i, b) in bars.enumerated() {
            guard let low = Int(exactly: (b.low / tick).rounded(.down)), let top = Int(exactly: (b.high / tick).rounded(.up)) else { continue }
            for k in low...min(max(low, top), low + 40) { at[k, default: ""].append(alphabet[i % alphabet.count]) }
        }
        let keys = at.keys.sorted()
        guard !keys.isEmpty else { return nil }
        let levels = keys.map { k -> Level in
            let letters = at[k] ?? ""
            return Level(price: Double(k) * tick, count: letters.count, letters: letters)
        }
        var poc = 0
        for i in levels.indices where levels[i].count > levels[poc].count { poc = i }
        let target = Double(levels.reduce(0) { $0 + $1.count }) * 0.7
        var covered = levels[poc].count, low = poc, high = poc
        while Double(covered) < target, low > 0 || high < levels.count - 1 {
            let below = low > 0 ? levels[low - 1].count : -1, above = high < levels.count - 1 ? levels[high + 1].count : -1
            if above >= below, high < levels.count - 1 { high += 1; covered += levels[high].count } else if low > 0 { low -= 1; covered += levels[low].count } else { break }
        }
        let first = bars.prefix(2)
        return TimeAtPrice(most: levels[poc].price, high: levels[high].price, low: levels[low].price,
                           firstHigh: first.map(\.high).max() ?? 0, firstLow: first.map(\.low).min() ?? 0, levels: levels, step: tick)
    }
}

/// Prices around the live one, highest first. Brokers send no sizes, so none are shown.
public struct LadderRow: Equatable, Identifiable {
    public var price: Double
    /// The row nearest the bid or the ask now.
    public var bid = false, ask = false
    public var id: Double { price }

    public static func rows(bid: Double, ask: Double, step: Double, each: Int = 9) -> [LadderRow] {
        guard bid > 0, ask >= bid, step > 0 else { return [] }
        let middle = ((bid + ask) / 2 / step).rounded()
        var rows = stride(from: each, through: -each, by: -1).map { LadderRow(price: (middle + Double($0)) * step) }
        func nearest(_ p: Double) -> Int { rows.indices.min { abs(rows[$0].price - p) < abs(rows[$1].price - p) } ?? 0 }
        let b = nearest(bid), a = nearest(ask)
        rows[b].bid = true
        rows[a].ask = true
        return rows
    }
}

/// Another market laid over the chart: both start level at the left edge.
public struct CompareLine: Equatable {
    /// One for each bar, in the chart's own prices; nan where the other has none.
    public var values: [Double]
    /// How far the other has moved since the left edge, in percent.
    public var percents: [Double]

    public static func of(_ bars: [CoreBar], _ other: [CoreBar], from: Int) -> CompareLine {
        var j = -1
        let closes = bars.map { b -> Double in
            while j + 1 < other.count, other[j + 1].time <= b.time { j += 1 }
            return j >= 0 ? other[j].close : .nan
        }
        guard let start = closes.indices.first(where: { $0 >= from && closes[$0].isFinite }), closes[start] > 0, bars[start].close > 0 else {
            let none = [Double](repeating: .nan, count: bars.count)
            return CompareLine(values: none, percents: none)
        }
        let base = closes[start], level = bars[start].close
        return CompareLine(values: closes.map { level * $0 / base }, percents: closes.map { ($0 / base - 1) * 100 })
    }
}

extension ChartViewport {
    /// The same place on the chart after the bars changed: on the newest one
    /// if it was there, and otherwise on the same moment.
    public func following(from old: [CoreBar], to new: [CoreBar]) -> ChartViewport {
        var v = self
        guard !old.isEmpty, !new.isEmpty else { v.showLatest(new.count); return v }
        if isLatest(old.count) { v.right += Double(new.count - old.count); return v }
        let i = min(max(Int(right.rounded(.down)), 0), old.count - 1), time = old[i].time
        let at = new.lastIndex { $0.time <= time } ?? 0
        v.right = Double(at) + (right - Double(i))
        return v
    }
}
