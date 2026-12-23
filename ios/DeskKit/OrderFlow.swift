import Foundation

// Order-flow frames, version 1 (docs/ORDERFLOW.md, "Frames"), and what the
// order-flow page draws from. The same rules as web/src/orderflow. Prices and
// sizes are whole numbers on the wire; `FlowMeta` says what they stand for.

public struct FlowVenue: Equatable, Identifiable {
    public var id: Int
    public var label: String
    public init(id: Int, label: String) { self.id = id; self.label = label }
}

public struct FlowMeta: Equatable {
    public var sym: String
    public var source: String
    /// Price decimals: a price is the whole number divided by 10^pd.
    public var pd: Int
    /// Size decimals: one lot is `lot / 10^qd`.
    public var qd: Int
    public var lot: Int
    public var heatMs: Int64
    public var barMs: Int64
    public var venues: [FlowVenue]

    public init(sym: String, source: String, pd: Int, qd: Int, lot: Int, heatMs: Int64 = 1000, barMs: Int64 = 60_000, venues: [FlowVenue] = []) {
        self.sym = sym; self.source = source; self.pd = pd; self.qd = qd; self.lot = lot
        self.heatMs = heatMs; self.barMs = barMs; self.venues = venues
    }

    public func price(_ whole: Int) -> Double { Double(whole) / pow(10, Double(pd)) }
    /// Coins, or contracts.
    public func size(_ lots: Int) -> Double { Double(lots) * Double(lot) / pow(10, Double(qd)) }
    /// Whole lots, at least one for any size above nothing.
    public func lots(_ size: Double) -> Int {
        let lots = (size * pow(10, Double(qd)) / Double(max(1, lot))).rounded()
        guard size > 0, lots.isFinite else { return 0 }
        return lots >= 9e15 ? Int.max : max(1, Int(lots))
    }
}

/// How much waited at each price during one slice of time.
public struct FlowHeat: Equatable {
    public var t: Int64
    public var d: Int64
    public var tick: Int
    /// The price of `q[0]`; `q[i]` is at `p0 + i * tick`.
    public var p0: Int
    public var q: [Int32]
    public var bid: Int
    public var ask: Int
    /// What waited near the middle on each side.
    public var bidDepth: Int
    public var askDepth: Int
    public var lo: Int
    public var hi: Int

    public init(t: Int64, d: Int64, tick: Int, p0: Int, q: [Int32], bid: Int = 0, ask: Int = 0, bidDepth: Int = 0, askDepth: Int = 0, lo: Int = 0, hi: Int = 0) {
        self.t = t; self.d = d; self.tick = tick; self.p0 = p0; self.q = q; self.bid = bid; self.ask = ask
        self.bidDepth = bidDepth; self.askDepth = askDepth; self.lo = lo; self.hi = hi
    }
}

/// What was bought and sold at one price.
public struct FlowCell: Equatable {
    public var price: Int
    public var buy: Int
    public var sell: Int
    public init(_ price: Int, _ buy: Int, _ sell: Int) { self.price = price; self.buy = buy; self.sell = sell }
    public var volume: Int { buy + sell }
    public var delta: Int { buy - sell }
}

public struct FlowTrades: Equatable {
    public var t: Int64
    public var d: Int64
    public var tick: Int
    public var cells: [FlowCell]
    public init(t: Int64, d: Int64, tick: Int, cells: [FlowCell]) { self.t = t; self.d = d; self.tick = tick; self.cells = cells }
}

public struct FlowBar: Equatable {
    public var t: Int64
    public var d: Int64
    public var tick: Int
    public var open: Int?
    public var high: Int?
    public var low: Int?
    public var close: Int?
    public var buy: Int
    public var sell: Int
    /// Bought minus sold since the day began, when the bar closed.
    public var running: Int
    public var trades: Int
    public var final: Bool
    /// Lowest price first.
    public var cells: [FlowCell]

    public init(t: Int64, d: Int64, tick: Int, open: Int? = nil, high: Int? = nil, low: Int? = nil, close: Int? = nil, buy: Int? = nil, sell: Int? = nil,
                running: Int = 0, trades: Int = 0, final: Bool = true, cells: [FlowCell]) {
        self.t = t; self.d = d; self.tick = tick; self.open = open; self.high = high; self.low = low; self.close = close
        self.buy = buy ?? cells.reduce(0) { $0 + $1.buy }
        self.sell = sell ?? cells.reduce(0) { $0 + $1.sell }
        self.running = running; self.trades = trades; self.final = final; self.cells = cells
    }
    public var delta: Int { buy - sell }
}

/// One price of the ladder.
public struct FlowLevel: Equatable {
    public var price: Int
    public var bid: Int
    public var ask: Int
    public var dayBuy: Int
    public var daySell: Int
    public var lateBuy: Int
    public var lateSell: Int
    public init(price: Int, bid: Int, ask: Int, dayBuy: Int = 0, daySell: Int = 0, lateBuy: Int = 0, lateSell: Int = 0) {
        self.price = price; self.bid = bid; self.ask = ask
        self.dayBuy = dayBuy; self.daySell = daySell; self.lateBuy = lateBuy; self.lateSell = lateSell
    }
}

public struct FlowBook: Equatable {
    public var t: Int64
    public var tick: Int
    public var bid: Int
    public var ask: Int
    /// Highest price first.
    public var levels: [FlowLevel]
    public init(t: Int64, tick: Int, bid: Int, ask: Int, levels: [FlowLevel]) { self.t = t; self.tick = tick; self.bid = bid; self.ask = ask; self.levels = levels }
}

/// One trade on the tape, with the fills that belong together joined.
public struct FlowPrint: Hashable {
    public var ms: Int64
    public var venue: Int
    public var bought: Bool
    public var price: Int
    public var lots: Int
    public var fills: Int
    public var levels: Int
    public var low: Int
    public var high: Int
    public init(ms: Int64, venue: Int, bought: Bool, price: Int, lots: Int, fills: Int = 1, levels: Int = 1, low: Int? = nil, high: Int? = nil) {
        self.ms = ms; self.venue = venue; self.bought = bought; self.price = price; self.lots = lots
        self.fills = fills; self.levels = levels; self.low = low ?? price; self.high = high ?? price
    }
}

public enum FlowMarkKind: String, CaseIterable, Codable {
    case largeLot = "large_lot", sweep, stopRun = "stop_run", iceberg, absorption, pulled

    public var label: String {
        switch self {
        case .largeLot: return "Large lot"
        case .sweep: return "Sweep"
        case .stopRun: return "Stop run"
        case .iceberg: return "Iceberg"
        case .absorption: return "Absorption"
        case .pulled: return "Pulled"
        }
    }

    /// Each mark has its own shape, so they differ by more than colour.
    public var glyph: String {
        switch self {
        case .largeLot: return "\u{25A0}"
        case .sweep: return "\u{00BB}"
        case .stopRun: return "\u{03DF}"
        case .iceberg: return "\u{25C6}"
        case .absorption: return "\u{25AE}"
        case .pulled: return "\u{2715}"
        }
    }
}

public struct FlowMark: Hashable {
    public var kind: FlowMarkKind
    public var t: Int64
    /// The exchange, or -1 for all of them together.
    public var venue: Int
    public var price: Int
    public var lots: Int
    /// 1 bought, -1 sold, 0 neither.
    public var side: Int
    /// "bid", "ask" or nil.
    public var book: String?
    public var low: Int
    public var high: Int
    public var count: Int
    public init(kind: FlowMarkKind, t: Int64, venue: Int = -1, price: Int, lots: Int, side: Int = 0, book: String? = nil, low: Int? = nil, high: Int? = nil, count: Int = 1) {
        self.kind = kind; self.t = t; self.venue = venue; self.price = price; self.lots = lots; self.side = side
        self.book = book; self.low = low ?? price; self.high = high ?? price; self.count = count
    }

    fileprivate var key: String { "\(kind.rawValue)|\(t)|\(venue)|\(price)|\(lots)" }
}

public enum FlowVenueState: String {
    case live, empty, syncing, stale

    /// A shape as well as a word.
    public var words: String {
        switch self {
        case .live: return "live"
        case .empty: return "waiting"
        case .syncing: return "syncing"
        case .stale: return "stale"
        }
    }
    public var shape: String {
        switch self {
        case .live: return "\u{25CF}"
        case .empty: return "\u{25CB}"
        case .syncing: return "\u{21BB}"
        case .stale: return "\u{25B2}"
        }
    }
}

public enum FlowRefusal: String {
    case off, certify, unknownSymbol = "unknown_symbol", notRunning = "not_running", other

    public var words: String {
        switch self {
        case .off: return "Order flow is switched off for this brand."
        case .certify: return "Your brand pays the exchange for this data for members who use it privately. Answer these to confirm that is you."
        case .unknownSymbol: return "There is no order flow for this market."
        case .notRunning: return "Order flow is not running on the server right now. It reconnects on its own."
        case .other: return "The server declined order flow for this market."
        }
    }

    /// Seconds until it is worth asking again; nil when asking again changes nothing.
    public var retryAfter: Double? { self == .notRunning ? 30 : nil }
}

public enum FlowFrame: Equatable {
    case meta(FlowMeta), heat(FlowHeat), trades(FlowTrades), bar(FlowBar), book(FlowBook)
    case tape([FlowPrint]), mark(FlowMark), status([Int: FlowVenueState])
    case caughtUp, gap(Int)

    /// The time a frame stands for in a replay; nil for one without a time.
    public var time: Int64? {
        switch self {
        case .heat(let h): return h.t
        case .trades(let t): return t.t
        case .book(let b): return b.t
        case .mark(let m): return m.t
        case .bar(let b): return b.t + b.d
        case .tape(let p): return p.first?.ms ?? 0
        case .meta, .status, .caughtUp, .gap: return nil
        }
    }
}

public enum FlowMessage: Equatable {
    case frame(sym: String, FlowFrame)
    case refused(FlowRefusal)
    /// The sign-in ran out; join again with a fresh one.
    case reauth

    public static func parse(_ data: Data) -> FlowMessage? {
        guard let object = try? RawJSON.object(data) else { return nil }
        return parse(object)
    }

    /// Nil for anything to leave alone: another type, another version, a kind
    /// added later, or a frame that is broken.
    public static func parse(_ o: [String: Any]) -> FlowMessage? {
        switch RawJSON.text(o["type"]) {
        case "reauth": return .reauth
        case "orderflow_refused": return .refused(FlowRefusal(rawValue: RawJSON.text(o["reason"]) ?? "") ?? .other)
        case "orderflow": break
        default: return nil
        }
        guard whole(o["v"]) == 1, let sym = RawJSON.text(o["sym"]), let kind = RawJSON.text(o["k"]), let frame = read(kind, sym, o) else { return nil }
        return .frame(sym: sym, frame)
    }

    // MARK: - reading

    fileprivate static func whole(_ value: Any?) -> Int? {
        guard let n = RawJSON.number(value), n == n.rounded(), abs(n) <= 9_007_199_254_740_991 else { return nil }
        return Int(n)
    }
    private static func above(_ value: Any?) -> Int? {
        guard let n = whole(value), n > 0 else { return nil }
        return n
    }
    /// Rows of at least `width` whole numbers.
    private static func rows(_ value: Any?, _ width: Int) -> [[Int]]? {
        guard let list = value as? [Any], list.count <= 4096 else { return nil }
        var out: [[Int]] = []
        out.reserveCapacity(list.count)
        for item in list {
            guard let row = item as? [Any], row.count >= width else { return nil }
            var numbers: [Int] = []
            for i in 0..<width {
                guard let n = whole(row[i]) else { return nil }
                numbers.append(n)
            }
            out.append(numbers)
        }
        return out
    }
    /// No size is near this; a silly one must not overflow the sums.
    private static func fair(_ size: Int) -> Int { min(100_000_000_000, max(0, size)) }
    private static func cells(_ value: Any?) -> [FlowCell]? { rows(value, 3)?.map { FlowCell($0[0], fair($0[1]), fair($0[2])) } }

    private static func read(_ kind: String, _ sym: String, _ o: [String: Any]) -> FlowFrame? {
        switch kind {
        case "meta":
            guard let pd = whole(o["pd"]), let qd = whole(o["qd"]), (0...12).contains(pd), (0...12).contains(qd),
                  let lot = above(o["lot"]), let heat = above(o["heat_ms"]), let bar = above(o["bar_ms"]) else { return nil }
            return .meta(FlowMeta(sym: sym, source: RawJSON.text(o["source"]) ?? "", pd: pd, qd: qd, lot: lot, heatMs: Int64(heat), barMs: Int64(bar), venues: FlowOffer.venues(o["venues"])))
        case "heat":
            guard let t = whole(o["t"]), let d = above(o["d"]), let tick = above(o["tick"]), let p0 = whole(o["p0"]),
                  let list = o["q"] as? [Any], list.count <= 8192 else { return nil }
            var q: [Int32] = []
            q.reserveCapacity(list.count)
            for item in list {
                guard let n = whole(item), n >= 0 else { return nil }
                q.append(Int32(clamping: n))
            }
            func n(_ key: String) -> Int { whole(o[key]) ?? 0 }
            return .heat(FlowHeat(t: Int64(t), d: Int64(d), tick: tick, p0: p0, q: q, bid: n("bb"), ask: n("ba"), bidDepth: n("bd"), askDepth: n("ad"), lo: n("lo"), hi: n("hi")))
        case "trades":
            guard let t = whole(o["t"]), let d = above(o["d"]), let tick = above(o["tick"]), let cells = cells(o["r"]) else { return nil }
            return .trades(FlowTrades(t: Int64(t), d: Int64(d), tick: tick, cells: cells))
        case "bar":
            guard let t = whole(o["t"]), let d = above(o["d"]), let tick = above(o["tick"]), let cells = cells(o["r"]) else { return nil }
            return .bar(FlowBar(t: Int64(t), d: Int64(d), tick: tick, open: whole(o["o"]), high: whole(o["h"]), low: whole(o["l"]), close: whole(o["c"]),
                                buy: whole(o["b"]), sell: whole(o["s"]), running: whole(o["cvd"]) ?? 0, trades: whole(o["n"]) ?? 0, final: whole(o["f"]) == 1,
                                cells: cells.sorted { $0.price < $1.price }))
        case "dom":
            guard let t = whole(o["t"]), let tick = above(o["tick"]), let list = rows(o["r"], 7) else { return nil }
            return .book(FlowBook(t: Int64(t), tick: tick, bid: whole(o["bb"]) ?? 0, ask: whole(o["ba"]) ?? 0, levels: list.map {
                FlowLevel(price: $0[0], bid: $0[1], ask: $0[2], dayBuy: $0[3], daySell: $0[4], lateBuy: $0[5], lateSell: $0[6])
            }))
        case "tape":
            guard let list = rows(o["p"], 9), list.allSatisfy({ abs($0[2]) == 1 }) else { return nil }
            return .tape(list.map { FlowPrint(ms: Int64($0[0]), venue: $0[1], bought: $0[2] == 1, price: $0[3], lots: $0[4], fills: $0[5], levels: $0[6], low: $0[7], high: $0[8]) })
        case "mark":
            guard let what = FlowMarkKind(rawValue: RawJSON.text(o["what"]) ?? ""), let t = whole(o["t"]), let p = whole(o["p"]), let q = whole(o["q"]),
                  let side = whole(o["a"]), abs(side) <= 1 else { return nil }
            return .mark(FlowMark(kind: what, t: Int64(t), venue: whole(o["x"]) ?? -1, price: p, lots: q, side: side, book: RawJSON.text(o["r"]),
                                  low: whole(o["lo"]), high: whole(o["hi"]), count: whole(o["n"]) ?? 1))
        case "status":
            var states: [Int: FlowVenueState] = [:]
            for item in RawJSON.list(o["venues"]) {
                let v = RawJSON.dict(item)
                if let id = whole(v["id"]), let state = FlowVenueState(rawValue: RawJSON.text(v["state"]) ?? "") { states[id] = state }
            }
            return .status(states)
        case "backlog_end": return .caughtUp
        case "gap": return .gap(whole(o["dropped"]) ?? 0)
        default: return nil
        }
    }
}

/// `GET /v1/orderflow`: what this brand has order flow for.
public struct FlowOffer: Equatable {
    public var enabled: Bool
    public var markets: [String]
    /// The brand has its own licensed gold feed, and whether this member may have it.
    public var goldOffered: Bool
    public var goldAnswered: Bool

    public static func parse(_ data: Data) throws -> FlowOffer {
        let o = try RawJSON.object(data)
        let gold = RawJSON.dict(o["brand_gold"])
        return FlowOffer(enabled: RawJSON.bool(o["enabled"]) ?? false,
                         markets: RawJSON.list(o["symbols"]).compactMap { RawJSON.text(RawJSON.dict($0)["sym"]) },
                         goldOffered: RawJSON.bool(gold["offered"]) ?? false, goldAnswered: RawJSON.bool(gold["certified"]) ?? false)
    }

    static func venues(_ value: Any?) -> [FlowVenue] {
        RawJSON.list(value).compactMap {
            let v = RawJSON.dict($0)
            guard let id = FlowMessage.whole(v["id"]), let label = RawJSON.text(v["label"]) else { return nil }
            return FlowVenue(id: id, label: label)
        }
    }
}

/// `GET /v1/orderflow/history`.
public struct FlowPast: Equatable {
    public var frames: [FlowFrame]
    /// The server sent the first part of the range only.
    public var cut: Bool

    public static func parse(_ data: Data) throws -> FlowPast {
        let o = try RawJSON.object(data)
        let frames = RawJSON.list(o["frames"]).compactMap { item -> FlowFrame? in
            if case .frame(_, let f)? = FlowMessage.parse(RawJSON.dict(item)) { return f }
            return nil
        }
        return FlowPast(frames: ordered(frames), cut: RawJSON.bool(o["truncated"]) ?? false)
    }

    /// In the order things happened; frames without a time first.
    public static func ordered(_ frames: [FlowFrame]) -> [FlowFrame] {
        frames.enumerated().sorted { a, b in
            let x = a.element.time ?? .min, y = b.element.time ?? .min
            return x == y ? a.offset < b.offset : x < y
        }.map(\.element)
    }
}

/// `GET /v1/me/orderflow/certification`: what the exchange asks about how
/// its gold data is used.
public struct FlowQuestions: Equatable {
    public struct Question: Equatable, Identifiable {
        public var id: String
        public var words: String
    }
    public var questions: [Question]

    public static func parse(_ data: Data) throws -> FlowQuestions {
        FlowQuestions(questions: RawJSON.list(try RawJSON.object(data)["questions"]).compactMap {
            let q = RawJSON.dict($0)
            guard let key = RawJSON.text(q["key"]), let words = RawJSON.text(q["question"]) else { return nil }
            return Question(id: key, words: words)
        })
    }

    /// Whether the answers count as private use.
    public static func isPrivate(_ data: Data) throws -> Bool {
        RawJSON.text(RawJSON.dict(try RawJSON.object(data)["certification"])["status"]) == "non_professional"
    }

    public static let professional = "Your answers mean the exchange counts you as a professional user. Your brand\u{2019}s licence covers private use only, so gold order flow is not available to you here."
}

// MARK: - what is kept

/// Everything the page draws from, in time order with one entry per time, so
/// live frames and history can arrive in any order.
public struct FlowStore {
    public struct Limits {
        public var cells: Int, bars: Int, marks: Int, prints: Int
        /// `cells`: how many numbers heat and trades may hold between them.
        public init(cells: Int = 6_000_000, bars: Int = 2880, marks: Int = 2000, prints: Int = 5000) {
            self.cells = cells; self.bars = bars; self.marks = marks; self.prints = prints
        }
    }

    public private(set) var meta: FlowMeta?
    public private(set) var heat: [FlowHeat] = []
    public private(set) var trades: [FlowTrades] = []
    public private(set) var bars: [FlowBar] = []
    public private(set) var marks: [FlowMark] = []
    public private(set) var prints: [FlowPrint] = []
    public private(set) var book: FlowBook?
    public private(set) var status: [Int: FlowVenueState] = [:]
    /// The hour before has arrived; what follows is live.
    public private(set) var caughtUp = false
    /// Goes up when a bar changes, so the sums are only done again then.
    public private(set) var barsChanged = 0
    private var limits: Limits
    private var held = 0
    private var markKeys: Set<String> = []

    public init(limits: Limits = Limits()) { self.limits = limits }

    public mutating func reset() {
        let changed = barsChanged
        self = FlowStore(limits: limits)
        barsChanged = changed + 1
    }

    /// The time of the newest thing held.
    public var newest: Int64 { max(heat.last?.t ?? 0, trades.last?.t ?? 0, bars.last?.t ?? 0) }

    public mutating func push(_ frame: FlowFrame) { add(frame, past: false); trim() }

    public mutating func merge(_ past: [FlowFrame]) {
        var known: Set<FlowPrint> = Set(prints)
        for frame in past {
            if case .tape(let list) = frame {
                for p in list where known.insert(p).inserted { prints.append(p) }
            } else { add(frame, past: true) }
        }
        prints = prints.enumerated().sorted { ($0.element.ms, $0.offset) < ($1.element.ms, $1.offset) }.map(\.element)
        trim()
    }

    /// The middle of the best bid and ask, as a price.
    public var mid: Double? {
        guard let meta else { return nil }
        if let book, book.bid > 0, book.ask > 0 { return (meta.price(book.bid) + meta.price(book.ask)) / 2 }
        guard let h = heat.suffix(5).last(where: { $0.bid > 0 && $0.ask > 0 }) else { return nil }
        return (meta.price(h.bid) + meta.price(h.ask)) / 2
    }

    /// The first index at or after a time, in a list in time order.
    public static func index<T>(_ items: [T], from time: Int64, _ at: (T) -> Int64) -> Int {
        var lo = 0, hi = items.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if at(items[mid]) < time { lo = mid + 1 } else { hi = mid }
        }
        return lo
    }

    private mutating func add(_ frame: FlowFrame, past: Bool) {
        switch frame {
        case .meta(let m): meta = m
        case .caughtUp: caughtUp = true
        case .gap: break
        case .status(let s): status = s
        case .book(let b): book = b
        case .tape(let p): prints += p
        case .heat(let h):
            // A live slice wins over the same second from history.
            let i = FlowStore.index(heat, from: h.t) { $0.t }
            if i < heat.count, heat[i].t == h.t {
                guard !past else { return }
                held += h.q.count - heat[i].q.count
                heat[i] = h
            } else { heat.insert(h, at: i); held += h.q.count }
        case .trades(let t):
            let i = FlowStore.index(trades, from: t.t) { $0.t }
            if i < trades.count, trades[i].t == t.t { held += (t.cells.count - trades[i].cells.count) * 3; trades[i] = t }
            else { trades.insert(t, at: i); held += t.cells.count * 3 }
        case .bar(let b):
            // A finished bar is never replaced by an unfinished copy of it.
            let i = FlowStore.index(bars, from: b.t) { $0.t }
            if i < bars.count, bars[i].t == b.t {
                guard b.final || !bars[i].final else { return }
                bars[i] = b
            } else { bars.insert(b, at: i) }
            barsChanged += 1
        case .mark(let m):
            guard markKeys.insert(m.key).inserted else { return }
            marks.insert(m, at: FlowStore.index(marks, from: m.t + 1) { $0.t })
        }
    }

    private mutating func trim() {
        if held > limits.cells {
            // Well under the limit, so the lists are not shifted every second.
            let target = limits.cells / 8 * 7
            var h = 0, t = 0
            while held > target, h < heat.count || t < trades.count {
                if h < heat.count, t >= trades.count || heat[h].t <= trades[t].t { held -= heat[h].q.count; h += 1 }
                else { held -= trades[t].cells.count * 3; t += 1 }
            }
            heat.removeFirst(h)
            trades.removeFirst(t)
        }
        if bars.count > limits.bars { bars.removeFirst(bars.count - limits.bars); barsChanged += 1 }
        if marks.count > limits.marks {
            for m in marks.prefix(marks.count - limits.marks) { markKeys.remove(m.key) }
            marks.removeFirst(marks.count - limits.marks)
        }
        if prints.count > limits.prints + limits.prints / 8 { prints.removeFirst(prints.count - limits.prints) }
    }
}

// MARK: - lining up with the chart

/// Exchange prices are not the broker's prices. This is the difference, the
/// chart's middle price less the order-flow one, over the last minute.
public struct FlowAligner {
    private var samples: [(at: Double, gap: Double)] = []
    private let window: Double, least: Int

    /// `window` in seconds.
    public init(window: Double = 60, least: Int = 5) { self.window = window; self.least = least }

    /// At most one pair a second. Prices more than 5% apart are another
    /// market, not a difference between two brokers, and are left out.
    @discardableResult
    public mutating func add(at: Double, chart: Double, flow: Double) -> Bool {
        guard chart > 0, flow > 0, at.isFinite, abs(chart - flow) <= flow * 0.05 else { return false }
        if let last = samples.last, at - last.at < 1 { return false }
        samples = samples.filter { $0.at > at - window }
        samples.append((at, chart - flow))
        return true
    }

    private func fresh(_ now: Double) -> [Double] { samples.filter { $0.at > now - window && $0.at <= now + 5 }.map { $0.gap } }
    public func ready(_ now: Double) -> Bool { fresh(now).count >= least }
    public func offset(_ now: Double) -> Double? {
        let gaps = fresh(now)
        return gaps.isEmpty ? nil : gaps.reduce(0, +) / Double(gaps.count)
    }
    public mutating func clear() { samples = [] }
}
