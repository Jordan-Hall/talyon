import CoreGraphics
import Foundation

/// One line of a study, a value for each candle; nan where there is none.
public struct DrawnLine: Equatable {
    public enum Kind: Equatable { case line, bars, dots }
    public var name: String
    public var values: [Double]
    public var kind: Kind
    /// The colour the script chose. Nil takes the chart's own.
    public var ink: Ink?

    public init(_ name: String, _ values: [Double], kind: Kind = .line, ink: Ink? = nil) {
        self.name = name; self.values = values; self.kind = kind; self.ink = ink
    }
}

/// A colour as a script writes it.
public struct Ink: Equatable {
    public var rgb: RGBHex
    public var alpha: Double

    /// "#RRGGBB", "#RRGGBBAA" or "rgba(r, g, b, a)".
    public static func read(_ value: Any?) -> Ink? {
        guard let text = (value as? String)?.trimmingCharacters(in: .whitespaces).lowercased() else { return nil }
        if text.hasPrefix("#") {
            let hex = String(text.dropFirst())
            guard hex.count == 6 || hex.count == 8, let all = UInt32(hex, radix: 16) else { return nil }
            return hex.count == 6 ? Ink(rgb: all, alpha: 1) : Ink(rgb: all >> 8, alpha: Double(all & 0xFF) / 255)
        }
        guard text.hasPrefix("rgb"), let open = text.firstIndex(of: "("), let close = text.lastIndex(of: ")"), open < close else { return nil }
        let parts = text[text.index(after: open)..<close].split(separator: ",").compactMap { Double($0.trimmingCharacters(in: .whitespaces)) }
        guard parts.count >= 3, parts.prefix(3).allSatisfy({ (0...255).contains($0) }) else { return nil }
        return Ink(rgb: UInt32(parts[0]) << 16 | UInt32(parts[1]) << 8 | UInt32(parts[2]), alpha: parts.count > 3 ? min(max(parts[3], 0), 1) : 1)
    }
}

extension Ink {
    /// Whether light words are easier to read on it than dark ones.
    public var isDark: Bool {
        let r = Double(rgb >> 16 & 0xFF), g = Double(rgb >> 8 & 0xFF), b = Double(rgb & 0xFF)
        return r * 0.299 + g * 0.587 + b * 0.114 < 140
    }
}

/// A price a study marks right across.
public struct DrawnLevel: Equatable {
    public var name: String
    public var price: Double
    public var ink: Ink?
    public init(_ name: String, _ price: Double, ink: Ink? = nil) { self.name = name; self.price = price; self.ink = ink }
}

/// What a script puts at one candle: an arrow, a shape or words.
public struct DrawnMark: Equatable {
    public enum Place: Equatable { case above, below, price }
    public var time: Int64
    public var price: Double
    public var place: Place
    /// The character it is drawn as; empty for words alone.
    public var glyph: String
    public var text: String
    public var ink: Ink?
}

public struct DrawnSegment: Equatable {
    public var from: Int64, fromPrice: Double, to: Int64, toPrice: Double
    public var ink: Ink?
}
public struct DrawnZone: Equatable {
    public var from: Int64, to: Int64, top: Double, bottom: Double
    public var text: String
    public var ink: Ink?
}
public struct DrawnBand: Equatable { public var time: Int64, ink: Ink }

/// Words in rows and columns that a script keeps in a corner of the chart.
public struct DrawnTable: Equatable {
    public struct Cell: Equatable { public var text: String, ink: Ink? }
    /// -1 is left or top, 0 the middle, 1 right or bottom.
    public var across: Int, down: Int
    public var rows: [[Cell]]

    /// "top_right", "position.bottom_center" and so on.
    static func read(_ item: Any) -> DrawnTable? {
        let o = RawJSON.dict(item), place = (RawJSON.text(o["position"]) ?? "").lowercased()
        var cells: [(row: Int, col: Int, cell: Cell)] = []
        for raw in RawJSON.list(o["cells"]) {
            let c = RawJSON.dict(raw)
            guard let row = RawJSON.number(c["row"]), let col = RawJSON.number(c["col"]), (0..<60).contains(row), (0..<20).contains(col) else { continue }
            cells.append((Int(row), Int(col), Cell(text: RawJSON.text(c["text"]) ?? "", ink: Ink.read(c["bg_color"]))))
        }
        guard let height = cells.map(\.row).max(), let width = cells.map(\.col).max() else { return nil }
        var rows = [[Cell]](repeating: [Cell](repeating: Cell(text: "", ink: nil), count: width + 1), count: height + 1)
        for c in cells { rows[c.row][c.col] = c.cell }
        return DrawnTable(across: place.contains("left") ? -1 : place.contains("center") ? 0 : 1,
                          down: place.contains("bottom") ? 1 : place.contains("middle") ? 0 : -1, rows: rows)
    }
}

/// A setting a script asks for.
public struct ScriptInput: Identifiable {
    public var name: String
    /// "int", "float", "bool", "string", "source" and so on.
    public var kind: String
    public var value: Any
    public var options: [String]
    public var id: String { name }
    public var isNumber: Bool { !(value is String) && !isSwitch && RawJSON.number(value) != nil }
    public var isSwitch: Bool { kind == "bool" || RawJSON.bool(value) != nil }
    public var text: String { (value as? String) ?? RawJSON.number(value).map(Format.volume) ?? "" }
}

/// A study worked out for the candles it was given, ready to draw.
public struct DrawnStudy: Identifiable {
    /// What `LiveChart.hidden` and `studyBoxes` call it.
    public var id: String
    public var title: String
    /// On the candles, rather than in a pane or box of its own.
    public var overlay: Bool
    public var lines: [DrawnLine] = []
    public var levels: [DrawnLevel] = []
    public var marks: [DrawnMark] = []
    public var segments: [DrawnSegment] = []
    public var zones: [DrawnZone] = []
    public var bands: [DrawnBand] = []
    /// The colour a script gives a candle, by its time.
    public var paints: [Int64: Ink] = [:]
    public var tables: [DrawnTable] = []
    public var inputs: [ScriptInput] = []
    /// The scale it always has. Nil fits what is on screen.
    public var fixed: ClosedRange<Double>?
    /// Why it is not drawn, in words.
    public var problem: String?

    public init(id: String, title: String, overlay: Bool, lines: [DrawnLine] = [], levels: [DrawnLevel] = [], problem: String? = nil) {
        self.id = id; self.title = title; self.overlay = overlay; self.lines = lines; self.levels = levels; self.problem = problem
    }

    /// The same study after `n` older candles were put in front.
    public func pushed(_ n: Int) -> DrawnStudy {
        guard n > 0 else { return self }
        var next = self
        for i in next.lines.indices { next.lines[i].values = [Double](repeating: .nan, count: n) + next.lines[i].values }
        return next
    }

    /// The same study on candles that have changed since it was worked out.
    public func aligned(from old: [CoreBar], to new: [CoreBar]) -> DrawnStudy {
        guard let was = old.first?.time, let now = new.first?.time, was != now else { return self }
        if let i = new.firstIndex(where: { $0.time == was }) { return pushed(i) }
        guard let j = old.firstIndex(where: { $0.time == now }) else { return self }
        var next = self
        for i in next.lines.indices { next.lines[i].values = Array(next.lines[i].values.dropFirst(j)) }
        return next
    }

    /// The scripts that are not on the candles, in the one box they share.
    public static let scriptBox = "pine"
    public static func together(_ scripts: [DrawnStudy]) -> DrawnStudy? {
        guard var all = scripts.first else { return nil }
        all.id = scriptBox
        all.title = scripts.map(\.title).joined(separator: " and ")
        all.lines = scripts.flatMap(\.lines)
        all.levels = scripts.flatMap(\.levels)
        if scripts.count > 1 { all.fixed = nil }
        return all
    }

    /// Its values at a candle: "52.1" or "3.2, 2.9".
    public func reading(_ i: Int, digits: Int) -> String {
        lines.compactMap { line -> String? in
            guard line.values.indices.contains(i), line.values[i].isFinite else { return nil }
            return Format.number(line.values[i], digits: digits)
        }.joined(separator: ", ")
    }

    /// The lowest and highest value over some candles, with room round it.
    public func range(_ shown: Range<Int>) -> ClosedRange<Double> {
        if id == "rsi" { return 0...100 }
        if let fixed { return fixed }
        var low = Double.infinity, high = -Double.infinity
        for line in lines {
            for i in shown.clamped(to: line.values.indices) where line.values[i].isFinite {
                low = min(low, line.values[i]); high = max(high, line.values[i])
            }
            if line.kind == .bars { low = min(low, 0); high = max(high, 0) }
        }
        guard low <= high else { return 0...1 }
        let pad = max((high - low) * 0.08, abs(high) * 1e-6, 1e-9)
        return (low - pad)...(high + pad)
    }
}

/// The studies this app works out itself.
public enum OwnStudies {
    public static let overlays = ["ema20", "ema50", "ema200", "sma20", "bollinger", "vwap", "supertrend", "levels"]
    public static let panes = ["rsi", "macd", "atr"]

    /// Everything of the app's own that is switched on and not hidden.
    public static func drawn(_ live: LiveChart, _ bars: [CoreBar]) -> [DrawnStudy] {
        guard !bars.isEmpty else { return [] }
        var out = overlays.filter { live.overlays.contains($0) && live.draws($0) }.map { overlay($0, live.settings, bars) }
        if panes.contains(live.pane), live.draws(live.pane) { out.append(pane(live.pane, live.settings, bars)) }
        return out
    }

    private static func overlay(_ key: String, _ s: StudySettings, _ bars: [CoreBar]) -> DrawnStudy {
        let closes = bars.map(\.close), name = s.name(key)
        var study = DrawnStudy(id: key, title: name, overlay: true)
        switch key {
        case "sma20": study.lines = [DrawnLine(name, ChartMath.sma(closes, s.whole(key)))]
        case "bollinger":
            let b = ChartMath.bollinger(closes, s.whole(key), s.value(key, "deviations"))
            study.lines = [DrawnLine("Middle", b[0]), DrawnLine("Upper", b[1]), DrawnLine("Lower", b[2])]
        case "vwap": study.lines = [DrawnLine(name, ChartMath.vwap(bars))]
        case "supertrend":
            let t = ChartMath.superTrend(bars, s.whole(key), s.value(key, "multiplier"))
            study.lines = [DrawnLine("Under the price", t[0]), DrawnLine("Over the price", t[1])]
        case "levels": study.levels = ChartMath.dayLevels(bars).map { DrawnLevel($0.label, $0.price) }
        default: study.lines = [DrawnLine(name, ChartMath.ema(closes, s.whole(key)))]
        }
        return study
    }

    private static func pane(_ key: String, _ s: StudySettings, _ bars: [CoreBar]) -> DrawnStudy {
        let closes = bars.map(\.close), name = s.name(key)
        switch key {
        case "macd":
            let m = ChartMath.macd(closes, fast: s.whole(key, "fast"), slow: s.whole(key, "slow"), signal: s.whole(key, "signal"))
            return DrawnStudy(id: key, title: name, overlay: false,
                              lines: [DrawnLine("Gap", m[2], kind: .bars), DrawnLine("MACD", m[0]), DrawnLine("Signal", m[1])],
                              levels: [DrawnLevel("0", 0)])
        case "atr": return DrawnStudy(id: key, title: name, overlay: false, lines: [DrawnLine(name, ChartMath.atr(bars, s.whole(key)))])
        default:
            return DrawnStudy(id: key, title: name, overlay: false, lines: [DrawnLine(name, ChartMath.rsi(closes, s.whole(key)))],
                              levels: [DrawnLevel("30", 30), DrawnLevel("70", 70)])
        }
    }
}

/// What a script drew, from the engine's answer: the same shape from the
/// engine in the app and from the brand's server.
public enum ScriptDrawing {
    public static func read(_ chart: [String: Any], id: String, title: String, bars: [CoreBar]) -> DrawnStudy {
        let named = RawJSON.text(chart["title"]).flatMap { $0.isEmpty ? nil : $0 } ?? title
        var study = DrawnStudy(id: id, title: named, overlay: RawJSON.bool(chart["overlay"]) ?? true)
        study.inputs = RawJSON.list(chart["inputs"]).compactMap(input)
        if let error = chart["error"] as? [String: Any] {
            let words = RawJSON.text(error["message"]) ?? "it could not be run"
            study.problem = RawJSON.number(error["line"]).map { "Line \(Int($0)): \(words)" } ?? words
            return study
        }
        study.lines = RawJSON.list(chart["plots"]).map { plot($0, bars) }
        study.levels = RawJSON.list(chart["hlines"]).compactMap { item in
            let o = RawJSON.dict(item)
            return RawJSON.number(o["price"]).map { DrawnLevel(RawJSON.text(o["title"]) ?? "", $0, ink: Ink.read(o["color"])) }
        }
        study.marks = RawJSON.list(chart["shapes"]).compactMap(shape) + RawJSON.list(chart["labels"]).compactMap(label)
        study.segments = RawJSON.list(chart["lines"]).compactMap(segment)
        study.zones = RawJSON.list(chart["boxes"]).compactMap(zone)
        study.bands = RawJSON.list(chart["bgcolors"]).compactMap { item in
            let o = RawJSON.dict(item)
            guard let t = time(o["time"]), let ink = Ink.read(o["color"]) else { return nil }
            return DrawnBand(time: t, ink: ink)
        }
        for item in RawJSON.list(chart["barcolors"]) {
            let o = RawJSON.dict(item)
            if let t = time(o["time"]), let ink = Ink.read(o["color"]) { study.paints[t] = ink }
        }
        study.tables = RawJSON.list(chart["tables"]).compactMap(DrawnTable.read)
        return study
    }

    private static func time(_ v: Any?) -> Int64? { (v as? NSNumber)?.int64Value }

    private static func input(_ item: Any) -> ScriptInput? {
        let o = RawJSON.dict(item)
        guard let name = o["name"] as? String, !name.isEmpty else { return nil }
        func given(_ v: Any?) -> Any? { v is NSNull ? nil : v }
        return ScriptInput(name: name, kind: RawJSON.text(o["kind"]) ?? "string", value: given(o["value"]) ?? given(o["default"]) ?? "",
                           options: RawJSON.list(o["options"]).compactMap { $0 as? String })
    }

    /// By time: a renko chart can have several bricks at one time, or none.
    private static func plot(_ item: Any, _ bars: [CoreBar]) -> DrawnLine {
        let o = RawJSON.dict(item)
        var at: [Int64: Double] = [:]
        for raw in RawJSON.list(o["points"]) {
            let pair = RawJSON.list(raw)
            if pair.count == 2, let t = time(pair[0]), let v = RawJSON.number(pair[1]) { at[t] = v }
        }
        let values = bars.map { at[$0.time] ?? .nan }
        let style = RawJSON.text(o["style"]) ?? "line"
        let kind: DrawnLine.Kind = ["histogram", "columns"].contains(style) ? .bars : ["circles", "cross"].contains(style) ? .dots : .line
        return DrawnLine(RawJSON.text(o["title"]) ?? "", values, kind: kind, ink: Ink.read(o["color"]))
    }

    private static func shape(_ item: Any) -> DrawnMark? {
        let o = RawJSON.dict(item)
        guard let t = time(o["time"]) else { return nil }
        let where_ = (RawJSON.text(o["location"]) ?? "").lowercased(), kind = (RawJSON.text(o["shape"]) ?? "").lowercased()
        let below = where_.contains("below") || where_.contains("bottom")
        let above = where_.contains("above") || where_.contains("top")
        let glyph: String
        if kind.contains("up") { glyph = "\u{25B2}" } else if kind.contains("down") { glyph = "\u{25BC}" }
        else if kind.contains("cross") { glyph = "\u{2715}" } else if kind.contains("diamond") { glyph = "\u{25C6}" }
        else if kind.contains("square") { glyph = "\u{25A0}" } else { glyph = "\u{25CF}" }
        return DrawnMark(time: t, price: RawJSON.number(o["price"]) ?? 0, place: below ? .below : above ? .above : .price,
                         glyph: glyph, text: RawJSON.text(o["text"]) ?? "", ink: Ink.read(o["color"]))
    }

    private static func label(_ item: Any) -> DrawnMark? {
        let o = RawJSON.dict(item)
        guard let t = time(o["time"]), let price = RawJSON.number(o["price"]), let text = o["text"] as? String, !text.isEmpty else { return nil }
        return DrawnMark(time: t, price: price, place: .price, glyph: "", text: text, ink: Ink.read(o["color"]))
    }

    private static func segment(_ item: Any) -> DrawnSegment? {
        let o = RawJSON.dict(item)
        guard let a = time(o["t1"]), let b = time(o["t2"]), let p = RawJSON.number(o["p1"]), let q = RawJSON.number(o["p2"]) else { return nil }
        return DrawnSegment(from: a, fromPrice: p, to: b, toPrice: q, ink: Ink.read(o["color"]))
    }

    private static func zone(_ item: Any) -> DrawnZone? {
        let o = RawJSON.dict(item)
        guard let a = time(o["t1"]), let b = time(o["t2"]), let top = RawJSON.number(o["top"]), let bottom = RawJSON.number(o["bottom"]) else { return nil }
        return DrawnZone(from: a, to: b, top: top, bottom: bottom, text: RawJSON.text(o["text"]) ?? "", ink: Ink.read(o["bg_color"]) ?? Ink.read(o["border_color"]))
    }
}

extension ChartMath {
    /// How much was traded at each price, lowest first: each candle's volume
    /// shared over the rows it passed through.
    public static func profile(_ bars: ArraySlice<CoreBar>, _ range: ClosedRange<Double>, rows: Int, log logged: Bool = false) -> [Double] {
        var out = [Double](repeating: 0, count: max(rows, 0))
        // Rows are as tall on the screen as each other, so on a log scale they are not in price.
        func level(_ p: Double) -> Double { logged ? log(p) : p }
        let size = (level(range.upperBound) - level(range.lowerBound)) / Double(max(rows, 1))
        guard rows > 0, size > 0 else { return out }
        for b in bars where b.volume.isFinite && b.volume > 0 && b.high >= range.lowerBound && b.low <= range.upperBound {
            func row(_ p: Double) -> Int { min(max(Int(((level(min(max(p, range.lowerBound), range.upperBound)) - level(range.lowerBound)) / size).rounded(.down)), 0), rows - 1) }
            let first = row(b.low), last = row(b.high)
            let share = b.volume / Double(last - first + 1)
            for i in first...last { out[i] += share }
        }
        return out
    }

    /// The candle a time falls in; nil before the first, and after a candle has ended.
    public static func bar(at time: Int64, _ bars: [CoreBar], seconds: Int64) -> Int? {
        guard let first = bars.first, time >= first.time, let at = place(time, bars, seconds: seconds) else { return nil }
        let i = min(Int(at), bars.count - 1)
        return time < bars[i].time + seconds ? i : nil
    }

    /// The candle a time falls in, or where it would be: scripts may draw into the empty space ahead.
    public static func place(_ time: Int64, _ bars: [CoreBar], seconds: Int64) -> Double? {
        guard let first = bars.first, let last = bars.last, seconds > 0 else { return nil }
        if time > last.time { return Double(bars.count - 1) + Double(time - last.time) / Double(seconds) }
        if time < first.time { return -Double(first.time - time) / Double(seconds) }
        var low = 0, high = bars.count - 1
        while low < high {
            let mid = (low + high + 1) / 2
            if bars[mid].time <= time { low = mid } else { high = mid - 1 }
        }
        return Double(low)
    }
}
