import CoreGraphics
import Foundation

/// What can be drawn on a chart, by the name every app saves
/// (web/src/chart/drawingTools.ts).
public enum DrawingTool: String, CaseIterable, Identifiable {
    case trend_line, hline, ray, hray, vline, channel, arrow, path, rect, fib, fib_ext, ellipse
    case anchored_vwap, frvp, price_range, text, long_position, short_position, measure

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .trend_line: return "Trend line"
        case .hline: return "Horizontal line"
        case .ray: return "Ray"
        case .hray: return "Horizontal ray"
        case .vline: return "Vertical line"
        case .channel: return "Parallel channel"
        case .arrow: return "Arrow"
        case .path: return "Path"
        case .rect: return "Zone"
        case .fib: return "Fibonacci"
        case .fib_ext: return "Fibonacci extension"
        case .ellipse: return "Ellipse"
        case .anchored_vwap: return "VWAP from a candle"
        case .frvp: return "Volume by price of a range"
        case .price_range: return "Price range"
        case .text: return "Text"
        case .long_position: return "Buy plan"
        case .short_position: return "Sell plan"
        case .measure: return "Ruler"
        }
    }
    public var icon: String {
        switch self {
        case .trend_line: return "line.diagonal"
        case .hline: return "minus"
        case .ray: return "arrow.up.right"
        case .hray: return "arrow.right"
        case .vline: return "poweron"
        case .channel: return "equal"
        case .arrow: return "arrow.up.forward"
        case .path: return "scribble"
        case .rect: return "rectangle"
        case .fib: return "list.number"
        case .fib_ext: return "list.bullet.indent"
        case .ellipse: return "oval"
        case .anchored_vwap: return "scope"
        case .frvp: return "chart.bar.xaxis"
        case .price_range: return "arrow.up.and.down"
        case .text: return "textformat"
        case .long_position: return "arrowtriangle.up"
        case .short_position: return "arrowtriangle.down"
        case .measure: return "ruler"
        }
    }
    /// How many presses it takes. A path goes on until Done.
    public var points: Int {
        switch self {
        case .hline, .hray, .vline, .anchored_vwap, .text: return 1
        case .channel, .fib_ext, .long_position, .short_position: return 3
        case .path: return .max
        default: return 2
        }
    }
    /// What to press next, in words.
    public func ask(_ placed: Int) -> String {
        switch self {
        case .path: return placed < 2 ? "Press each point of the path." : "Press the next point, or Done."
        case .long_position, .short_position: return ["Press the entry price.", "Press where the stop would be.", "Press the target."][min(placed, 2)]
        case .channel where placed == 2: return "Press how wide the channel is."
        case .fib_ext where placed == 2: return "Press where the pullback ended."
        case .text: return "Press where the words go."
        case .anchored_vwap: return "Press the candle it starts from."
        default: return points == 1 ? "Press where it goes." : placed == 0 ? "Press where it starts." : "Press where it ends."
        }
    }
}

public struct DrawingPoint: Equatable {
    /// Seconds, UTC.
    public var time: Int64
    public var price: Double
    public init(time: Int64, price: Double) { self.time = time; self.price = price }
}

/// One drawing, in the shape every app saves. What this app does not know about it is kept.
public struct ChartMarking: Identifiable, Equatable {
    public var id: String
    /// Kept as text: another app may have a tool this one does not.
    public var tool: String
    public var color: String
    public var points: [DrawingPoint]
    public var text: String?
    public var locked: Bool
    public var width: Double?
    /// Only on this timeframe. Empty shows on all of them.
    public var timeframe: String
    private var raw: [String: Any] = [:]

    /// In the order they are offered. The words go with the colour, which is never the only way to tell.
    public static let colours: [(hex: String, name: String)] = [
        ("#e0b25c", "Gold"), ("#4ecb8d", "Green"), ("#e5484d", "Red"), ("#7fa8d9", "Blue"), ("#ffffff", "White"), ("#b57bee", "Purple"),
    ]

    public init(tool: DrawingTool, points: [DrawingPoint], color: String = ChartMarking.colours[0].hex, text: String? = nil, id: String? = nil) {
        self.id = id ?? "d-" + UUID().uuidString.lowercased()
        self.tool = tool.rawValue; self.points = points; self.color = color; self.text = text
        locked = false
        width = nil
        timeframe = ""
    }

    public var kind: DrawingTool? { DrawingTool(rawValue: tool) }
    public var name: String { kind?.label ?? "Drawing" }

    public static func parse(_ value: Any?) -> ChartMarking? {
        guard let o = value as? [String: Any], let id = o["id"] as? String, !id.isEmpty, let tool = o["tool"] as? String, let color = o["color"] as? String else { return nil }
        let list = RawJSON.list(o["points"])
        let points = list.compactMap { raw -> DrawingPoint? in
            let p = RawJSON.dict(raw)
            guard let t = RawJSON.number(p["time"]), abs(t) < 1e12, let price = RawJSON.number(p["price"]) else { return nil }
            return DrawingPoint(time: Int64(t), price: price)
        }
        guard !points.isEmpty, points.count == list.count else { return nil }
        var d = ChartMarking(tool: .hline, points: points, color: color, text: o["text"] as? String, id: id)
        d.tool = tool
        d.locked = RawJSON.bool(o["locked"]) ?? false
        d.width = RawJSON.number(o["width"])
        d.timeframe = (o["timeframe"] as? String) ?? ""
        d.raw = o
        return d
    }

    public var json: [String: Any] {
        var o = raw
        o["id"] = id; o["tool"] = tool; o["color"] = color
        o["points"] = points.map { ["time": $0.time, "price": $0.price] as [String: Any] }
        if let text { o["text"] = text }
        if locked || raw["locked"] != nil { o["locked"] = locked }
        if let width { o["width"] = RawJSON.wire(width) }
        if !timeframe.isEmpty || raw["timeframe"] != nil { o["timeframe"] = timeframe }
        return o
    }

    public static func == (a: ChartMarking, b: ChartMarking) -> Bool {
        a.id == b.id && a.tool == b.tool && a.color == b.color && a.points == b.points && a.text == b.text && a.locked == b.locked && a.width == b.width && a.timeframe == b.timeframe
    }

    public func shows(on now: String) -> Bool { timeframe.isEmpty || timeframe.caseInsensitiveCompare(now) == .orderedSame }

    /// A market without its broker's ending: XAUUSD+ and XAUUSDm are XAUUSD.
    public static func market(_ symbol: String) -> String {
        let text = symbol.trimmingCharacters(in: .whitespacesAndNewlines)
        let plain = text.prefix { $0.isASCII && ($0.isUppercase || $0.isNumber) }
        return plain.count >= 3 ? String(plain) : text.uppercased()
    }
}

/// Where a chart puts times and prices on the screen.
public struct DrawingSpace {
    public var view: ChartViewport
    public var scale: ClosedRange<Double>
    public var bars: [CoreBar]
    public var seconds: Int64
    public init(view: ChartViewport, scale: ClosedRange<Double>, bars: [CoreBar], seconds: Int64) {
        self.view = view; self.scale = scale; self.bars = bars; self.seconds = seconds
    }

    public var width: CGFloat { view.plot.width }
    public var height: CGFloat { view.plot.height }
    /// The middle of the candle, or of where one would be past the last.
    public func x(_ time: Int64) -> CGFloat {
        guard let i = ChartMath.place(time, bars, seconds: seconds) else { return 0 }
        return CGFloat(Double(view.plot.width) - (view.right - i - 0.5) * view.barWidth)
    }
    public func y(_ price: Double) -> CGFloat { CGFloat(view.y(price, scale)) }
    public func price(_ y: CGFloat) -> Double { view.price(atY: Double(y), scale) }
    public func at(_ p: DrawingPoint) -> CGPoint { pixel(p) }
    func pixel(_ p: DrawingPoint) -> CGPoint { CGPoint(x: x(p.time), y: y(p.price)) }

    /// The time under `x`, on a candle or counted on past the last one.
    public func time(_ x: CGFloat) -> Int64 {
        guard let last = bars.last else { return 0 }
        let i = max(0, view.index(atX: Double(x)))
        return i < bars.count ? bars[i].time : last.time + Int64(i - bars.count + 1) * seconds
    }

    /// The point under a press, pulled to the candle's own prices when asked to.
    public func point(_ at: CGPoint, magnet: Magnet = .off, near: CGFloat = 24) -> DrawingPoint {
        let free = DrawingPoint(time: time(at.x), price: price(at.y))
        guard magnet != .off, !bars.isEmpty else { return free }
        let b = bars[min(max(view.index(atX: Double(at.x)), 0), bars.count - 1)]
        guard let best = [b.high, b.low, b.open, b.close].min(by: { abs(y($0) - at.y) < abs(y($1) - at.y) }) else { return free }
        return magnet == .strong || abs(y(best) - at.y) <= near ? DrawingPoint(time: b.time, price: best) : free
    }
}

/// Whether points are pulled to a candle's open, high, low or close.
public enum Magnet: String, CaseIterable {
    case off, weak, strong
    public var label: String {
        switch self {
        case .off: return "Magnet off"
        case .weak: return "Magnet, when close"
        case .strong: return "Magnet, always"
        }
    }
    public var next: Magnet { self == .off ? .weak : self == .weak ? .strong : .off }
}

/// A drawing as plain shapes, ready to be painted.
public struct DrawingArt: Equatable {
    public enum Tone: Equatable { case own, gain, loss }
    public struct Line: Equatable { public var from: CGPoint, to: CGPoint, dashed = false }
    public struct Fill: Equatable { public var corners: [CGPoint], tone: Tone, alpha: Double, edge: Bool }
    public struct Words: Equatable { public var text: String, at: CGPoint, plate = false }
    public var fills: [Fill] = []
    public var ovals: [CGRect] = []
    public var lines: [Line] = []
    public var dots: [CGPoint] = []
    public var words: [Words] = []
}

extension ChartMarking {
    public static let fibLevels = [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1]
    public static let fibExtension = [0, 0.618, 1, 1.272, 1.618, 2, 2.618]

    /// The y at `x` on the straight line through a and b.
    private static func along(_ a: CGPoint, _ b: CGPoint, _ x: CGFloat) -> CGFloat {
        abs(b.x - a.x) < 1e-3 ? a.y : a.y + (b.y - a.y) / (b.x - a.x) * (x - a.x)
    }
    private static func box(_ a: CGPoint, _ b: CGPoint) -> [CGPoint] { [a, CGPoint(x: b.x, y: a.y), b, CGPoint(x: a.x, y: b.y)] }

    public var extensions: [(ratio: Double, price: Double)] {
        guard points.count >= 3 else { return [] }
        return ChartMarking.fibExtension.map { ($0, points[2].price + (points[1].price - points[0].price) * $0) }
    }

    /// The average price paid since a candle, a value for each one from there on.
    public static func vwap(_ bars: [CoreBar], from time: Int64) -> [(index: Int, value: Double)] {
        var money = 0.0, size = 0.0, out: [(index: Int, value: Double)] = []
        for (i, b) in bars.enumerated() where b.time >= time {
            let v = max(b.volume, 1)
            money += (b.high + b.low + b.close) / 3 * v
            size += v
            out.append((i, money / size))
        }
        return out
    }

    public struct Profile: Equatable { public var low: Double, high: Double, volumes: [Double], most: Int }
    /// Volume by price between two times, whichever way round they are.
    public static func profile(_ bars: [CoreBar], _ a: Int64, _ b: Int64, rows: Int = 24) -> Profile? {
        let inside = bars.filter { $0.time >= min(a, b) && $0.time <= max(a, b) }
        guard let low = inside.map(\.low).min(), let high = inside.map(\.high).max(), high > low else { return nil }
        let step = (high - low) / Double(rows)
        var volumes = [Double](repeating: 0, count: rows)
        func row(_ p: Double) -> Int { min(max(Int(((p - low) / step).rounded(.down)), 0), rows - 1) }
        for b in inside {
            let first = row(b.low), last = row(b.high)
            for i in first...last { volumes[i] += max(b.volume, 1) / Double(last - first + 1) }
        }
        var most = 0
        for i in volumes.indices where volumes[i] > volumes[most] { most = i }
        return Profile(low: low, high: high, volumes: volumes, most: most)
    }

    /// `digits` and `pip` are the market's; a pip of 0 leaves pips out.
    public func art(_ s: DrawingSpace, digits: Int, pip: Double = 0) -> DrawingArt {
        var art = DrawingArt()
        guard let kind else { return art }
        let p = points.map(s.pixel)
        let a = p[0], b = p.count > 1 ? p[1] : nil, c = p.count > 2 ? p[2] : nil
        func line(_ from: CGPoint, _ to: CGPoint, dashed: Bool = false) { art.lines.append(.init(from: from, to: to, dashed: dashed)) }
        func price(_ v: Double) -> String { Format.price(v, digits: digits) }
        switch kind {
        case .hline: line(CGPoint(x: 0, y: a.y), CGPoint(x: s.width, y: a.y))
        case .hray: line(a, CGPoint(x: s.width, y: a.y))
        case .vline: line(CGPoint(x: a.x, y: 0), CGPoint(x: a.x, y: s.height))
        case .trend_line: if let b { line(a, b) }
        case .ray:
            if let b {
                let end: CGFloat = b.x >= a.x ? s.width : 0
                line(a, CGPoint(x: end, y: ChartMarking.along(a, b, end)))
            }
        case .arrow:
            if let b {
                line(a, b)
                let angle = atan2(b.y - a.y, b.x - a.x)
                for turn in [2.6, -2.6] as [CGFloat] { line(b, CGPoint(x: b.x + 14 * cos(angle + turn), y: b.y + 14 * sin(angle + turn))) }
            }
        case .path: for (from, to) in zip(p, p.dropFirst()) { line(from, to) }
        case .rect: if let b { art.fills.append(.init(corners: ChartMarking.box(a, b), tone: .own, alpha: 0.14, edge: true)) }
        case .ellipse: if let b { art.ovals.append(CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y))) }
        case .text: art.words.append(.init(text: text.flatMap { $0.isEmpty ? nil : $0 } ?? "Text", at: a))
        case .channel:
            guard let b else { break }
            guard let c else { line(a, b); break }
            let dy = c.y - ChartMarking.along(a, b, c.x), end: CGFloat = b.x >= a.x ? s.width : 0
            let far = CGPoint(x: end, y: ChartMarking.along(a, b, end)), a2 = CGPoint(x: a.x, y: a.y + dy), far2 = CGPoint(x: end, y: far.y + dy)
            art.fills.append(.init(corners: [a, far, far2, a2], tone: .own, alpha: 0.1, edge: false))
            line(a, far); line(a2, far2)
        case .fib:
            guard let b else { break }
            let left = min(a.x, b.x), right = max(a.x, b.x)
            for f in ChartMarking.fibLevels {
                let v = points[0].price + (points[1].price - points[0].price) * f, y = s.y(v)
                line(CGPoint(x: left, y: y), CGPoint(x: right, y: y))
                art.words.append(.init(text: "\(String(format: "%.3f", f)) (\(price(v)))", at: CGPoint(x: left + 4, y: y - 3)))
            }
        case .fib_ext:
            guard let b else { break }
            line(a, b, dashed: true)
            guard let c else { break }
            line(b, c, dashed: true)
            let left = min(a.x, c.x)
            for level in extensions {
                let y = s.y(level.price)
                guard y >= 0, y <= s.height else { continue }
                line(CGPoint(x: left, y: y), CGPoint(x: max(a.x, c.x) + 120, y: y))
                art.words.append(.init(text: "\(String(format: "%.3f", level.ratio)) (\(price(level.price)))", at: CGPoint(x: left + 4, y: y - 3)))
            }
        case .anchored_vwap:
            let path = ChartMarking.vwap(s.bars, from: points[0].time).map { CGPoint(x: CGFloat(s.view.x($0.index)), y: s.y($0.value)) }
            for (from, to) in zip(path, path.dropFirst()) where to.x >= 0 && from.x <= s.width { line(from, to) }
            art.dots.append(a)
        case .frvp:
            guard let b, let profile = ChartMarking.profile(s.bars, points[0].time, points[1].time), profile.volumes[profile.most] > 0 else { break }
            let left = min(a.x, b.x), width = max(4, abs(b.x - a.x)), step = (profile.high - profile.low) / Double(profile.volumes.count)
            for (i, v) in profile.volumes.enumerated() where v > 0 {
                let y1 = s.y(profile.low + Double(i + 1) * step), y2 = s.y(profile.low + Double(i) * step)
                let to = left + CGFloat(v / profile.volumes[profile.most]) * width * 0.7
                art.fills.append(.init(corners: ChartMarking.box(CGPoint(x: left, y: min(y1, y2)), CGPoint(x: to, y: max(y1, y2) - 1)), tone: .own, alpha: i == profile.most ? 0.55 : 0.25, edge: false))
            }
            art.fills.append(.init(corners: ChartMarking.box(CGPoint(x: left, y: s.y(profile.high)), CGPoint(x: left + width, y: s.y(profile.low))), tone: .own, alpha: 0, edge: true))
        case .price_range:
            guard let b else { break }
            art.fills.append(.init(corners: ChartMarking.box(a, b), tone: .own, alpha: 0.14, edge: true))
            let move = abs(points[1].price - points[0].price)
            let percent = points[0].price == 0 ? 0 : move / points[0].price * 100
            art.words.append(.init(text: "\(Format.number(move, digits: digits)) (\(Format.number(percent))%)", at: CGPoint(x: min(a.x, b.x) + 6, y: min(a.y, b.y) + 16)))
        case .long_position, .short_position:
            guard let b else { break }
            let right = max(a.x + 130, b.x, c?.x ?? 0)
            art.fills.append(.init(corners: ChartMarking.box(a, CGPoint(x: right, y: b.y)), tone: .loss, alpha: 0.22, edge: true))
            art.words.append(.init(text: "Stop \(price(points[1].price))", at: CGPoint(x: a.x + 6, y: b.y > a.y ? b.y - 4 : b.y + 14)))
            guard let c else { break }
            art.fills.append(.init(corners: ChartMarking.box(a, CGPoint(x: right, y: c.y)), tone: .gain, alpha: 0.22, edge: true))
            art.words.append(.init(text: "Target \(price(points[2].price))", at: CGPoint(x: a.x + 6, y: c.y > a.y ? c.y - 4 : c.y + 14)))
            let risk = abs(points[0].price - points[1].price), reward = abs(points[2].price - points[0].price)
            art.words.append(.init(text: "\(kind == .long_position ? "\u{25B2} Buy" : "\u{25BC} Sell") \(price(points[0].price)), \(Format.number(risk > 1e-9 ? reward / risk : 0)) to 1", at: CGPoint(x: a.x + 6, y: a.y + 4), plate: true))
        case .measure:
            guard let b else { break }
            art.fills.append(.init(corners: ChartMarking.box(a, b), tone: points[1].price >= points[0].price ? .gain : .loss, alpha: 0.16, edge: true))
            let read = Ruler(from: points[0], to: points[1], bars: s.bars, seconds: s.seconds)
            let left = min(a.x, b.x) + 4, top = min(a.y, b.y)
            // Over the box, or inside it when there is no room there.
            let first = top > 36 ? top - 20 : top + 14
            art.words.append(.init(text: read.distance(digits: digits, pip: pip), at: CGPoint(x: left, y: first), plate: true))
            art.words.append(.init(text: read.span, at: CGPoint(x: left, y: first + 16), plate: true))
        }
        return art
    }

    // MARK: pressing and moving

    private static func distance(_ p: CGPoint, _ a: CGPoint, _ b: CGPoint) -> CGFloat {
        let dx = b.x - a.x, dy = b.y - a.y, long = dx * dx + dy * dy
        let t = long == 0 ? 0 : max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / long))
        return hypot(p.x - a.x - t * dx, p.y - a.y - t * dy)
    }

    /// Whether a press at `at` is on this drawing.
    public func isHit(_ at: CGPoint, _ s: DrawingSpace, reach: CGFloat = 8) -> Bool {
        guard let kind else { return false }
        let p = points.map(s.pixel), a = p[0], b = p.count > 1 ? p[1] : nil, c = p.count > 2 ? p[2] : nil
        func inside(_ q: CGPoint, _ r: CGPoint) -> Bool {
            at.x >= min(q.x, r.x) - reach && at.x <= max(q.x, r.x) + reach && at.y >= min(q.y, r.y) - reach && at.y <= max(q.y, r.y) + reach
        }
        switch kind {
        case .text: return inside(CGPoint(x: a.x, y: a.y - 12), CGPoint(x: a.x + 7 * CGFloat(max((text ?? "Text").count, 4)), y: a.y))
        case .fib_ext:
            guard let c else { return false }
            return at.x >= min(a.x, c.x) - reach && at.x <= max(a.x, c.x) + 120 && extensions.contains { abs(s.y($0.price) - at.y) <= reach }
        case .frvp:
            guard let b, let profile = ChartMarking.profile(s.bars, points[0].time, points[1].time) else { return false }
            return inside(CGPoint(x: a.x, y: s.y(profile.high)), CGPoint(x: b.x, y: s.y(profile.low)))
        case .long_position, .short_position:
            guard let b, let c else { return false }
            return inside(CGPoint(x: a.x, y: min(a.y, b.y, c.y)), CGPoint(x: max(a.x + 130, b.x, c.x), y: max(a.y, b.y, c.y)))
        case .rect, .fib, .ellipse, .price_range, .measure: return b.map { inside(a, $0) } ?? false
        case .anchored_vwap where hypot(at.x - a.x, at.y - a.y) <= reach: return true
        default: return art(s, digits: 2).lines.contains { ChartMarking.distance(at, $0.from, $0.to) <= reach }
        }
    }

    /// The point of this drawing under a press, if one is close enough to hold.
    public func handle(_ at: CGPoint, _ s: DrawingSpace, reach: CGFloat) -> Int? {
        let away = points.indices.map { i -> (Int, CGFloat) in
            let p = s.pixel(points[i])
            // A line right across is held anywhere along it.
            return (i, hypot(kind == .hline ? 0 : p.x - at.x, kind == .vline ? 0 : p.y - at.y))
        }
        return away.min { $0.1 < $1.1 }.flatMap { $0.1 <= reach ? $0.0 : nil }
    }

    /// The topmost drawing under a press.
    public static func hit(_ all: [ChartMarking], _ at: CGPoint, _ s: DrawingSpace, reach: CGFloat = 8) -> ChartMarking? {
        all.last { $0.isHit(at, s, reach: reach) }
    }

    /// With one point put somewhere else.
    public func moving(point i: Int, to p: DrawingPoint) -> ChartMarking {
        guard points.indices.contains(i) else { return self }
        var next = self
        next.points[i] = p
        return next
    }

    /// Moved whole, by whole candles and by a distance on the screen.
    public func moved(byBars n: Int, dy: CGFloat, _ s: DrawingSpace) -> ChartMarking {
        var next = self
        for i in next.points.indices {
            let p = points[i]
            var time = p.time + Int64(n) * s.seconds
            // Over a weekend the next candle is not a fixed time away.
            if let at = s.bars.firstIndex(where: { $0.time == p.time }), s.bars.indices.contains(at + n) { time = s.bars[at + n].time }
            next.points[i] = DrawingPoint(time: time, price: s.price(s.y(p.price) + dy))
        }
        return next
    }
}

/// What lies between two points of the chart.
public struct Ruler: Equatable {
    public var move: Double, percent: Double, candles: Int, seconds: Int64

    public init(from a: DrawingPoint, to b: DrawingPoint, bars: [CoreBar], seconds each: Int64) {
        move = b.price - a.price
        percent = a.price == 0 ? 0 : (b.price - a.price) / a.price * 100
        let i = ChartMath.place(a.time, bars, seconds: each) ?? 0, j = ChartMath.place(b.time, bars, seconds: each) ?? 0
        candles = Int(abs(j - i).rounded())
        seconds = abs(b.time - a.time)
    }

    /// "+12.40, +0.47%, 124 pips"
    public func distance(digits: Int, pip: Double) -> String {
        let main = "\(Format.signed(move, digits: digits)), \(Format.signed(percent))%"
        return pip > 0 ? "\(main), \(Format.number(abs(move) / pip, digits: 1)) pips" : main
    }
    /// "12 candles, 3h"
    public var span: String { "\(candles) \(candles == 1 ? "candle" : "candles"), \(Ruler.time(seconds))" }

    public static func time(_ seconds: Int64) -> String {
        let s = abs(seconds), d = s / 86_400, h = s % 86_400 / 3600, m = s % 3600 / 60
        if d > 0 { return h > 0 ? "\(d)d \(h)h" : "\(d)d" }
        if h > 0 { return m > 0 ? "\(h)h \(m)m" : "\(h)h" }
        return "\(m)m"
    }
}
