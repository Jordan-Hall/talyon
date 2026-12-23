import Foundation

// A closed trade on the chart at the time it was taken, played back one candle
// at a time (web/src/trading/trade-replay.ts and replay-learning.ts).

public struct TradeReview: Equatable {
    public enum Kind: Equatable {
        case signal, entry, partial, exit
        public var label: String {
            switch self {
            case .signal: return "Signal"
            case .entry: return "Entry"
            case .partial: return "Part"
            case .exit: return "Exit"
            }
        }
    }
    public struct Mark: Equatable { public var kind: Kind, time: Int64, price: Double?, volume: Double }

    public var symbol: String
    public var isBuy: Bool
    public var openTime, closeTime: Int64
    public var entry: Double
    public var exit: Double?
    public var stop: Double?
    public var targets: [Double]
    public var marks: [Mark]
    public var net: Double?

    /// From one position's deals. The stop or target is known only when the
    /// broker stamped the closing deal "[sl 2640.5]" or "[tp 2660]".
    public static func from(_ deals: [CoreDeal], signalTime: Int64? = nil) -> TradeReview? {
        let sorted = deals.sorted { ($0.time, $0.ticket) < ($1.time, $1.ticket) }
        let ins = sorted.filter { $0.entry == "in" || $0.entry == "in_out" }
        let outs = sorted.filter { ["out", "in_out", "out_by"].contains($0.entry) }
        guard let first = ins.first, let last = outs.last ?? ins.last else { return nil }
        var marks: [Mark] = signalTime.map { [Mark(kind: .signal, time: $0, price: nil, volume: 0)] } ?? []
        marks += ins.map { Mark(kind: .entry, time: $0.time, price: $0.price, volume: $0.volume) }
        marks += outs.enumerated().map { i, d in Mark(kind: i == outs.count - 1 ? .exit : .partial, time: d.time, price: d.price, volume: d.volume) }
        var stop: Double?, targets: [Double] = []
        for d in outs {
            guard let stamp = stamped(d.comment) else { continue }
            if stamp.isStop { stop = stop ?? stamp.price } else if !targets.contains(stamp.price) { targets.append(stamp.price) }
        }
        return TradeReview(symbol: first.symbol, isBuy: first.side == "buy", openTime: first.time, closeTime: last.time, entry: average(ins),
                           exit: outs.isEmpty ? nil : average(outs), stop: stop, targets: targets, marks: marks,
                           net: outs.isEmpty ? nil : sorted.reduce(0) { $0 + $1.net })
    }

    private static func average(_ rows: [CoreDeal]) -> Double {
        let volume = rows.reduce(0) { $0 + $1.volume }
        return volume > 0 ? rows.reduce(0) { $0 + $1.price * $1.volume } / volume : rows.last?.price ?? 0
    }

    static func stamped(_ comment: String) -> (isStop: Bool, price: Double)? {
        let text = comment.lowercased()
        for (tag, isStop) in [("[sl", true), ("[tp", false)] {
            guard let at = text.range(of: tag) else { continue }
            let rest = text[at.upperBound...]
            guard let space = rest.first, space.isWhitespace else { continue }
            let digits = rest.drop { $0.isWhitespace }.prefix { $0.isNumber || $0 == "." }
            if let price = Double(digits), price > 0 { return (isStop, price) }
        }
        return nil
    }

    /// When the channel's message came: the opening comment ends with its number ("Omegas Pulses 4203").
    public static func signalTime(_ comment: String, _ history: [SignalRecord]) -> Int64? {
        let text = comment.trimmingCharacters(in: .whitespaces)
        guard let gap = text.lastIndex(of: " "), let id = Int64(text[text.index(after: gap)...]) else { return nil }
        let channel = text[..<gap].trimmingCharacters(in: .whitespaces)
        guard !channel.isEmpty else { return nil }
        for row in history where row.message.messageId == id && row.message.atMs > 0 {
            if !row.message.channel.isEmpty, row.message.channel != channel { continue }
            return row.message.atMs / 1000
        }
        return nil
    }
}

/// Which candles a review shows.
public struct ReviewWindow: Equatable {
    public static let frames: [(name: String, seconds: Int64)] = [("M1", 60), ("M5", 300), ("M15", 900), ("H1", 3600)]
    static let warmUp = 150, lead: Int64 = 40, tail: Int64 = 30, most = 2000

    public var seconds: Int64
    /// Candles strictly before this time.
    public var before: Int64
    public var count: Int
    /// The replay starts here, with everything earlier already shown.
    public var replayFrom: Int64
    /// The trade is too long for this timeframe, so its start is cut off.
    public var cut: Bool

    /// The first timeframe that fits the trade in 120 candles.
    public static func usual(_ open: Int64, _ close: Int64) -> String {
        let long = max(0, close - open)
        return frames.first { long / $0.seconds <= 120 }?.name ?? "H1"
    }
    public init(_ frame: String, open: Int64, close: Int64) {
        let tf = Self.frames.first { $0.name == frame }?.seconds ?? 3600
        let openBar = open / tf * tf, closeBar = max(open, close) / tf * tf
        let span = Int((closeBar - openBar) / tf) + 1
        seconds = tf
        before = closeBar + (Self.tail + 1) * tf
        count = min(Self.warmUp + span + Int(Self.tail), Self.most)
        replayFrom = openBar - Self.lead * tf
        cut = span + Int(Self.tail) > Self.most
    }

    /// One candle for each time, oldest first, with wicks that cover the body.
    public static func tidy(_ bars: [CoreBar]) -> [CoreBar] {
        var byTime: [Int64: CoreBar] = [:]
        for b in bars {
            let prices = [b.open, b.high, b.low, b.close]
            guard b.time > 0, prices.allSatisfy({ $0.isFinite && $0 > 0 }), let high = prices.max(), let low = prices.min() else { continue }
            byTime[b.time] = CoreBar(time: b.time, open: b.open, high: high, low: low, close: b.close, volume: b.volume)
        }
        return byTime.values.sorted { $0.time < $1.time }
    }

    /// The candle holding this time; nil off either end.
    public static func candle(_ bars: [CoreBar], _ time: Int64, _ seconds: Int64) -> Int? {
        guard let first = bars.first, let last = bars.last, time >= first.time, time < last.time + seconds else { return nil }
        var low = 0, high = bars.count - 1
        while low < high {
            let mid = (low + high + 1) / 2
            if bars[mid].time <= time { low = mid } else { high = mid - 1 }
        }
        return low
    }
}

/// How many candles are shown, whether it plays, and how fast.
public struct ReviewReplay: Equatable {
    public static let speeds = [1, 2, 5, 10]
    public private(set) var total, start, shown: Int
    public private(set) var playing = false
    public var speed = 1

    /// Opens on the finished trade; playing starts again from just before it.
    public init(_ bars: [CoreBar], from: Int64) {
        total = bars.count
        start = min(max(bars.firstIndex { $0.time >= from } ?? bars.count, 1), max(bars.count, 1))
        shown = bars.count
    }
    public var finished: Bool { shown >= total }
    public var pause: Double { 1 / Double(max(1, speed)) }

    public mutating func toggle() {
        if playing { playing = false; return }
        if finished { shown = start }
        playing = total > 0
    }
    public mutating func tick() {
        guard playing else { return }
        shown = min(total, shown + 1)
        if finished { playing = false }
    }
    public mutating func step(_ by: Int) { go(shown + by) }
    public mutating func go(_ to: Int) { shown = min(total, max(min(1, total), to)); playing = false }
    public mutating func showAll() { go(total) }
    public mutating func restart() { go(start) }
}

/// What the candles say about the trade, in the same words as Android (chart/ReplayLearning.kt).
public struct ReviewLesson: Equatable {
    /// Another set-up in the same candles that ran without the trader.
    public struct Missed: Equatable, Identifiable {
        /// The candle it became known on.
        public var index: Int
        public var label: String
        /// How far it ran, in price.
        public var ran: Double
        public var id: String { "\(index) \(label)" }
    }

    /// The furthest it went against and for the trade, in price.
    public var against, inFavour: Double
    /// How much of the best move the exit kept, 0 to 100.
    public var kept: Double
    /// After the exit: how far it carried on, and how far it turned back.
    public var carriedOn, turnedBack: Double
    public var words: String
    /// The three that ran furthest.
    public var missed: [Missed]
    /// Decimals that keep a distance readable: 0.00025 on EURUSD, 1.250 on USDJPY, 12.40 on gold.
    public var decimals: Int

    static func distanceDecimals(_ price: Double) -> Int { price < 20 ? 5 : price < 500 ? 3 : 2 }

    public static func work(_ bars: [CoreBar], _ t: TradeReview, entry: Int?, exit: Int?, events: [StructureEvent] = []) -> ReviewLesson? {
        guard let entry, bars.indices.contains(entry) else { return nil }
        let end = exit.map { $0 >= entry ? min($0, bars.count - 1) : bars.count - 1 } ?? bars.count - 1
        let out = t.exit ?? bars[end].close
        func up(_ b: CoreBar, _ from: Double) -> Double { max(0, t.isBuy ? b.high - from : from - b.low) }
        func down(_ b: CoreBar, _ from: Double) -> Double { max(0, t.isBuy ? from - b.low : b.high - from) }
        let during = bars[entry...end], after = bars[min(end + 1, bars.count)..<min(end + 31, bars.count)]
        let best = during.map { up($0, t.entry) }.max() ?? 0, worst = during.map { down($0, t.entry) }.max() ?? 0
        let made = (out - t.entry) * (t.isBuy ? 1 : -1)
        let kept = best > 1e-9 ? min(100, max(0, made / best * 100)) : 0
        let more = after.map { up($0, out) }.max() ?? 0, back = after.map { down($0, out) }.max() ?? 0
        let later = after.map { up($0, t.entry) }.max() ?? 0
        let usual = max(1e-6, averageRange(Array(bars[...end])))
        let lost = (t.net ?? made) < 0
        let decimals = distanceDecimals(t.entry)
        func p(_ v: Double) -> String { String(format: "%.\(decimals)f", v) }
        let share = String(format: "%.0f%%", kept)

        let words: String
        if lost, later >= max(usual * 1.2, worst * 1.25) {
            words = "You were taken out at a loss, then price went \(p(later)) your way. A wider stop, or waiting for the sweep first, could have kept you in."
        } else if !lost, more > max(usual * 1.2, abs(made) * 0.6) {
            words = "Price ran \(p(more)) further your way after you got out. Leaving part of the trade on with a trailing stop would have caught some of it."
        } else if !lost, back > usual {
            words = "Good exit. You kept \(share) of the best move, then price turned \(p(back)) against you."
        } else if lost, best >= usual * 1.2 {
            words = "This trade was \(p(best)) in profit before it lost. Moving the stop to breakeven on the way would have protected it."
        } else if lost {
            words = "It went \(p(best)) your way at best and \(p(worst)) against you."
        } else {
            words = "It went \(p(best)) your way at best and \(p(worst)) against you. You kept \(share) of the best move."
        }
        return ReviewLesson(against: worst, inFavour: best, kept: kept, carriedOn: more, turnedBack: back, words: words,
                            missed: missed(bars, events, entry: entry, end: end, usual: usual), decimals: decimals)
    }

    /// Breaks and order blocks away from the trade that then ran at least one and a half usual candles.
    private static func missed(_ bars: [CoreBar], _ events: [StructureEvent], entry: Int, end: Int, usual: Double) -> [Missed] {
        var found: [Missed] = []
        for e in events {
            let name: String
            switch e.kind.lowercased() {
            case "bos": name = "Break of structure"
            case "choch": name = "Change of character"
            case "order_block": name = "Order block"
            default: continue
            }
            let at = e.knownAt
            guard at >= 0, at <= bars.count - 5, at < max(0, entry - 2) || at > end + 1 else { continue }
            let from = bars[at].close, last = min(bars.count - 1, at + 15)
            var best = 0.0
            for b in bars[(at + 1)...last] { best = max(best, e.bullish ? b.high - from : from - b.low) }
            if best >= usual * 1.5 { found.append(Missed(index: at, label: "\(e.bullish ? "\u{25B2} Buy" : "\u{25BC} Sell") \(name)", ran: best)) }
        }
        // The furthest first; of two the same, the one that came first in the list.
        let order = found.indices.sorted { found[$0].ran != found[$1].ran ? found[$0].ran > found[$1].ran : $0 < $1 }
        return order.prefix(3).map { found[$0] }
    }

    static func averageRange(_ bars: [CoreBar]) -> Double {
        guard !bars.isEmpty else { return 0 }
        let from = max(0, bars.count - 14)
        let sum = (from..<bars.count).reduce(0.0) { total, i in
            let b = bars[i], last = i > 0 ? bars[i - 1].close : b.open
            return total + max(b.high - b.low, abs(b.high - last), abs(b.low - last))
        }
        return sum / Double(bars.count - from)
    }
}

/// Lines through the candles, each point worked out only from what came before it.
public enum ReviewLines {
    public static func ema(_ bars: [CoreBar], _ period: Int) -> [Double] {
        var out = [Double](repeating: .nan, count: bars.count)
        guard period > 0, bars.count >= period else { return out }
        var now = bars.prefix(period).reduce(0) { $0 + $1.close } / Double(period)
        out[period - 1] = now
        let k = 2 / Double(period + 1)
        for i in period..<bars.count { now = bars[i].close * k + now * (1 - k); out[i] = now }
        return out
    }
    /// The average price by volume, starting again each day.
    public static func vwap(_ bars: [CoreBar]) -> [Double] {
        var day: Int64 = -1, money = 0.0, volume = 0.0
        return bars.map { b in
            if b.time / 86_400 != day { day = b.time / 86_400; money = 0; volume = 0 }
            let v = b.volume > 0 ? b.volume : max(1e-6, b.high - b.low)
            money += (b.high + b.low + b.close) / 3 * v
            volume += v
            return money / volume
        }
    }
}
