import CoreGraphics
import Foundation

/// The chart's own studies, the same sums as the web (web/src/chart/chart-math.ts).
/// A value is nan until there are enough candles for it.
public enum ChartMath {
    private static func blank(_ n: Int) -> [Double] { [Double](repeating: .nan, count: n) }

    public static func sma(_ v: [Double], _ period: Int) -> [Double] {
        var out = blank(v.count)
        guard period > 0 else { return out }
        var sum = 0.0
        for i in v.indices {
            sum += v[i]
            if i >= period { sum -= v[i - period] }
            if i >= period - 1 { out[i] = sum / Double(period) }
        }
        return out
    }

    /// Starts from the plain average of the first `period` values there are.
    public static func ema(_ v: [Double], _ period: Int) -> [Double] {
        var out = blank(v.count)
        guard period > 0 else { return out }
        let k = 2 / Double(period + 1)
        var seed = 0.0, seen = 0
        var last: Double?
        for i in v.indices where v[i].isFinite {
            if let was = last {
                last = v[i] * k + was * (1 - k)
            } else {
                seed += v[i]; seen += 1
                if seen == period { last = seed / Double(period) }
            }
            if let last { out[i] = last }
        }
        return out
    }

    public static func bollinger(_ v: [Double], _ period: Int, _ width: Double) -> [[Double]] {
        let mid = sma(v, period)
        var upper = blank(v.count), lower = blank(v.count)
        for i in v.indices where mid[i].isFinite {
            let window = v[(i - period + 1)...i]
            let spread = (window.reduce(0) { $0 + ($1 - mid[i]) * ($1 - mid[i]) } / Double(period)).squareRoot()
            upper[i] = mid[i] + width * spread
            lower[i] = mid[i] - width * spread
        }
        return [mid, upper, lower]
    }

    public static func rsi(_ v: [Double], _ period: Int) -> [Double] {
        var out = blank(v.count)
        guard period > 0, v.count > period else { return out }
        var up = 0.0, down = 0.0
        func value() -> Double { down == 0 ? 100 : 100 - 100 / (1 + up / down) }
        for i in 1..<v.count {
            let d = v[i] - v[i - 1], n = Double(period)
            if i <= period {
                up += max(d, 0) / n
                down += max(-d, 0) / n
                if i == period { out[i] = value() }
            } else {
                up = (up * (n - 1) + max(d, 0)) / n
                down = (down * (n - 1) + max(-d, 0)) / n
                out[i] = value()
            }
        }
        return out
    }

    /// The line, its signal and the bars between them.
    public static func macd(_ v: [Double], fast: Int, slow: Int, signal: Int) -> [[Double]] {
        let line = zip(ema(v, fast), ema(v, slow)).map { $0 - $1 }
        let smooth = ema(line, signal)
        return [line, smooth, zip(line, smooth).map { $0 - $1 }]
    }

    public static func atr(_ bars: [CoreBar], _ period: Int) -> [Double] {
        var out = blank(bars.count)
        guard period > 0 else { return out }
        var sum = 0.0
        for (i, b) in bars.enumerated() {
            let was = i > 0 ? bars[i - 1].close : b.open
            let range = max(b.high - b.low, abs(b.high - was), abs(b.low - was))
            if i < period {
                sum += range
                if i == period - 1 { out[i] = sum / Double(period) }
            } else { out[i] = (out[i - 1] * Double(period - 1) + range) / Double(period) }
        }
        return out
    }

    /// One line for when it is under the price and one for when it is over.
    public static func superTrend(_ bars: [CoreBar], _ period: Int, _ width: Double) -> [[Double]] {
        let ranges = atr(bars, period)
        var under = blank(bars.count), over = blank(bars.count)
        var top = 0.0, bottom = 0.0, rising = true, started = false
        for (i, b) in bars.enumerated() where ranges[i].isFinite {
            let mid = (b.high + b.low) / 2, newTop = mid + width * ranges[i], newBottom = mid - width * ranges[i]
            if !started {
                top = newTop; bottom = newBottom; rising = b.close >= mid; started = true
            } else {
                let was = bars[i - 1].close
                top = newTop < top || was > top ? newTop : top
                bottom = newBottom > bottom || was < bottom ? newBottom : bottom
                if rising && b.close < bottom { rising = false } else if !rising && b.close > top { rising = true }
            }
            if rising { under[i] = bottom } else { over[i] = top }
        }
        return [under, over]
    }

    /// Starts again each day (UTC).
    public static func vwap(_ bars: [CoreBar]) -> [Double] {
        var out = blank(bars.count)
        var day = Int64.min, money = 0.0, size = 0.0
        for (i, b) in bars.enumerated() {
            if b.time / 86_400 != day { day = b.time / 86_400; money = 0; size = 0 }
            money += (b.high + b.low + b.close) / 3 * b.volume
            size += b.volume
            if size > 0 { out[i] = money / size }
        }
        return out
    }

    /// The day's open, high and low so far, and the high and low of the day before.
    public static func dayLevels(_ bars: [CoreBar]) -> [(label: String, price: Double)] {
        guard let last = bars.last else { return [] }
        let today = last.time / 86_400
        let now = bars.filter { $0.time / 86_400 == today }
        var out: [(label: String, price: Double)] = []
        if let was = bars.last(where: { $0.time / 86_400 < today })?.time {
            let before = bars.filter { $0.time / 86_400 == was / 86_400 }
            if let high = before.map(\.high).max(), let low = before.map(\.low).min() {
                out += [("Last day\u{2019}s high", high), ("Last day\u{2019}s low", low)]
            }
        }
        if let open = now.first?.open { out.append(("Day open", open)) }
        return out
    }

    // MARK: axes, by the rule every Talyon chart shares

    /// A round step that divides `range` into roughly `lines` gaps, rounded up.
    public static func niceStep(_ range: Double, _ lines: Int) -> Double {
        guard range > 0, range.isFinite else { return 1 }
        let raw = range / Double(max(1, lines)), size = pow(10, floor(log10(raw))), norm = raw / size
        let steps: [Double] = [1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10]
        return (steps.first { norm <= $0 } ?? 10) * size
    }

    public static func priceTicks(low: Double, high: Double, lines: Int) -> [Double] {
        guard low.isFinite, high.isFinite, high > low, lines > 0 else { return [] }
        let step = niceStep(high - low, lines)
        var out: [Double] = [], p = (low / step).rounded(.up) * step
        while p <= high + step * 1e-6 && out.count < lines * 3 {
            out.append((p / step).rounded() * step)
            p += step
        }
        return out
    }

    public static let timeSteps: [Int64] = [60, 300, 900, 1800, 3600, 7200, 14_400, 21_600, 43_200, 86_400, 172_800, 604_800,
                                            1_209_600, 2_592_000, 7_776_000, 15_552_000, 31_536_000]
    public static func niceTimeStep(_ wanted: Double, bar: Int64) -> Int64 {
        timeSteps.first { Double($0) >= wanted && $0 >= bar } ?? max(31_536_000, bar)
    }

    public static func seconds(_ timeframe: String) -> Int64 {
        switch timeframe {
        case "M1": return 60
        case "M5": return 300
        case "M15": return 900
        case "M30": return 1800
        case "H1": return 3600
        case "H4": return 14_400
        case "W1": return 604_800
        default: return 86_400
        }
    }

    /// Candles in time order, one for each time, without ones no chart could draw.
    public static func clean(_ bars: [CoreBar]) -> [CoreBar] {
        var unique: [Int64: CoreBar] = [:]
        for b in bars where [b.open, b.high, b.low, b.close].allSatisfy({ $0.isFinite && abs($0) <= 1e100 })
            && b.time >= 0 && b.high >= max(b.open, b.close) && b.low <= min(b.open, b.close) { unique[b.time] = b }
        return unique.values.sorted { $0.time < $1.time }
    }

    /// `fresh` put onto the candles already there, or nil when there is a gap
    /// between them (or nothing there), so only the fresh ones can be shown.
    public static func joined(_ bars: [CoreBar], _ fresh: [CoreBar], seconds: Int64) -> [CoreBar]? {
        guard let last = bars.last else { return nil }
        guard let first = fresh.first else { return bars }
        return first.time > last.time + seconds ? nil : clean(bars + fresh)
    }

    /// The candles with a live price in: the last one moves, or a new one starts.
    public static func live(_ bars: [CoreBar], price: Double, timeMs: Int64, seconds: Int64) -> [CoreBar] {
        guard let last = bars.last, price > 0, price.isFinite, seconds > 0, timeMs / 1000 >= last.time else { return bars }
        var out = bars
        let now = timeMs / 1000
        if now < last.time + seconds {
            out[out.count - 1].high = max(last.high, price)
            out[out.count - 1].low = min(last.low, price)
            out[out.count - 1].close = price
        } else {
            // Bars open on the broker's grid, not always UTC's: count on from the last one.
            let start = last.time + (now - last.time) / seconds * seconds
            out.append(CoreBar(time: start, open: price, high: price, low: price, close: price))
        }
        return out
    }
}

extension ScaleMode {
    /// Where the lines across the chart go: at round figures of what the axis says.
    public func ticks(_ scale: ClosedRange<Double>, base: Double, lines: Int) -> [Double] {
        guard self == .percent || self == .indexed100, abs(base) > 1e-12 else { return ChartMath.priceTicks(low: scale.lowerBound, high: scale.upperBound, lines: lines) }
        let share = { (p: Double) in (p / base - 1) * 100 }
        return ChartMath.priceTicks(low: share(scale.lowerBound), high: share(scale.upperBound), lines: lines).map { base * (1 + $0 / 100) }
    }
}

/// Which part of the candles is on screen and at what scale. x is in candles,
/// so nothing jumps when a new one arrives.
public struct ChartViewport: Equatable {
    public var plot: CGSize
    /// Points for each candle.
    public var barWidth: Double
    /// The candle number at the right edge; past the last one is empty space.
    public var right: Double
    /// Set by hand, so new prices do not change it. Nil follows the candles.
    public var range: ClosedRange<Double>?
    /// How prices are spread up the side.
    public var mode = ScaleMode.linear

    public static let gap = 4.0
    static let widths = 1.5...60.0

    public init(plot: CGSize = .zero, barWidth: Double = 7, right: Double = 0, range: ClosedRange<Double>? = nil) {
        self.plot = plot; self.barWidth = barWidth; self.right = right; self.range = range
    }

    public mutating func showLatest(_ count: Int) { right = Double(count) + ChartViewport.gap }

    public func isLatest(_ count: Int) -> Bool { right >= Double(count) }

    /// The middle of candle `i`.
    public func x(_ i: Int) -> Double { Double(plot.width) - (right - Double(i) - 0.5) * barWidth }
    public func index(atX x: Double) -> Int { Int((right - (Double(plot.width) - x) / barWidth).rounded(.down)) }

    public func visible(_ count: Int) -> Range<Int> {
        guard count > 0, plot.width > 0 else { return 0..<0 }
        let first = max(0, min(count, index(atX: 0))), last = max(first, min(count, index(atX: Double(plot.width)) + 1))
        return first..<last
    }

    /// The prices on screen. `lines` are kept in view with the candles.
    public func scale(_ bars: [CoreBar], with lines: [[Double]] = []) -> ClosedRange<Double> {
        if let range { return range }
        let seen = visible(bars.count), shown = bars[seen]
        guard var low = shown.map(\.low).min(), var high = shown.map(\.high).max() else { return 0...1 }
        for line in lines {
            for i in seen.clamped(to: line.indices) where line[i].isFinite { low = min(low, line[i]); high = max(high, line[i]) }
        }
        let pad = max((high - low) * 0.08, abs(high) * 1e-6, 1e-9)
        return (low - pad)...(high + pad)
    }

    /// A price as the distance it is drawn at, and back: every sum about the
    /// price scale goes through these two.
    private func level(_ price: Double, _ scale: ClosedRange<Double>) -> Double { mode == .log && scale.lowerBound > 0 ? log(max(price, 1e-12)) : price }
    private func priced(_ level: Double, _ scale: ClosedRange<Double>) -> Double { mode == .log && scale.lowerBound > 0 ? exp(level) : level }

    public func y(_ price: Double, _ scale: ClosedRange<Double>) -> Double {
        let low = level(scale.lowerBound, scale), high = level(scale.upperBound, scale)
        let share = (high - level(price, scale)) / (high - low)
        return (mode == .inverted ? 1 - share : share) * Double(plot.height)
    }
    public func price(atY y: Double, _ scale: ClosedRange<Double>) -> Double {
        let low = level(scale.lowerBound, scale), high = level(scale.upperBound, scale)
        let share = y / Double(max(plot.height, 1))
        return priced(high - (mode == .inverted ? 1 - share : share) * (high - low), scale)
    }
    /// A price moved up or down the screen by `dy` points.
    public func price(_ price: Double, movedBy dy: Double, _ scale: ClosedRange<Double>) -> Double { self.price(atY: y(price, scale) + dy, scale) }

    private mutating func keepInReach(_ count: Int) {
        let across = Double(plot.width) / barWidth
        right = min(max(right, min(5, Double(count))), Double(count) + max(ChartViewport.gap, across * 0.7))
    }

    /// Moves the candles with the finger. Up and down only moves a scale set by hand.
    public func panned(dx: Double, dy: Double, count: Int) -> ChartViewport {
        var v = self
        v.right -= dx / barWidth
        v.keepInReach(count)
        if let range, plot.height > 0 {
            let a = price(range.lowerBound, movedBy: -dy, range), b = price(range.upperBound, movedBy: -dy, range)
            if a.isFinite, b.isFinite, a < b { v.range = a...b }
        }
        return v
    }

    /// Down squeezes the prices together, up spreads them out.
    public func stretchedPrice(dy: Double, from scale: ClosedRange<Double>) -> ChartViewport {
        var v = self
        let factor = exp(min(max(dy / Double(max(plot.height, 1)) * 2, -4), 4))
        let low = level(scale.lowerBound, scale), high = level(scale.upperBound, scale), mid = (low + high) / 2
        let half = max((high - low) / 2 * factor, abs(mid) * 1e-9, 1e-12)
        let a = priced(mid - half, scale), b = priced(mid + half, scale)
        if a.isFinite, b.isFinite, a < b { v.range = a...b }
        return v
    }

    /// Left makes candles narrower, right wider; the right edge stays.
    public func stretchedTime(dx: Double, count: Int) -> ChartViewport {
        zoomed(by: exp(dx / Double(max(plot.width, 1)) * 2), at: Double(plot.width), count: count)
    }

    /// Candles `factor` times as wide, with the one under `x` staying there.
    public func zoomed(by factor: Double, at x: Double, count: Int) -> ChartViewport {
        guard factor.isFinite, factor > 0 else { return self }
        var v = self
        v.barWidth = min(max(barWidth * factor, ChartViewport.widths.lowerBound), ChartViewport.widths.upperBound)
        let held = right - (Double(plot.width) - x) / barWidth
        v.right = held + (Double(plot.width) - x) / v.barWidth
        v.keepInReach(count)
        return v
    }

    /// After candles were added: older ones push everything along, new ones
    /// carry on only when the latest was on screen.
    public func grown(older: Int, newer: Int, countBefore: Int) -> ChartViewport {
        var v = self
        v.right += Double(older) + (isLatest(countBefore) ? Double(newer) : 0)
        return v
    }
}

/// How many charts fit, and how they are laid out.
public enum ChartGrid: String, CaseIterable {
    case one, across, down, three, four

    public var label: String {
        switch self {
        case .one: return "1"
        case .across: return "2 side by side"
        case .down: return "2 stacked"
        case .three: return "3"
        case .four: return "4"
        }
    }
    public var count: Int {
        switch self {
        case .one: return 1
        case .across, .down: return 2
        case .three: return 3
        case .four: return 4
        }
    }

    /// Rows of charts from the top.
    public var rows: [Int] {
        switch self {
        case .one: return [1]
        case .across: return [2]
        case .down: return [1, 1]
        case .three: return [1, 2]
        case .four: return [2, 2]
        }
    }

    /// A chart smaller than this cannot be read or touched.
    public static let least = CGSize(width: 160, height: 150)

    public func fits(_ size: CGSize) -> Bool {
        let across = CGFloat(rows.max() ?? 1), down = CGFloat(rows.count)
        return self == .one || (size.width / across >= ChartGrid.least.width && size.height / down >= ChartGrid.least.height)
    }

    /// This one, or the most charts that fit when it does not.
    public func fitted(_ size: CGSize) -> ChartGrid {
        if fits(size) { return self }
        return ChartGrid.allCases.filter { $0.count < count && $0.fits(size) }.max { $0.count < $1.count } ?? .one
    }
}
