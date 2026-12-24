import CoreGraphics
import Foundation

// Settings, words, the ladder and replay of the order-flow page: the same
// rules and words as web/src/orderflow.

/// Kept on this device for each sign-in, under the web's names.
public struct FlowSettings: Codable, Equatable {
    public enum Mode: String, Codable, CaseIterable {
        case bidask, delta, volume, imbalance
        public var label: String {
            switch self {
            case .bidask: return "Sold \u{00D7} bought"
            case .delta: return "Delta"
            case .volume: return "Volume"
            case .imbalance: return "Imbalance"
            }
        }
    }
    public enum Range: String, Codable, CaseIterable {
        case session, visible, fixed
        public var label: String { self == .session ? "Today" : self == .visible ? "On screen" : "Fixed range" }
    }
    public enum Side: String, Codable, CaseIterable {
        case all, buy, sell
        public var label: String { self == .all ? "Both" : self == .buy ? "\u{25B2} Buys" : "\u{25BC} Sells" }
    }

    public var venues = [0, 1, 2]
    /// How long each slice of heat is in history and replay, in milliseconds.
    public var heatRes = 1000
    public var fixedScale = false
    public var fixedLo = 0.1
    public var fixedHi = 25.0
    public var bubbleMin = 0.05
    public var largeLot = 2.0
    public var tapeMin = 0.1
    public var tapeSide = Side.all
    /// -1 for every exchange.
    public var tapeVenue = -1
    public var footprintMode = Mode.bidask
    public var ratioPct = 300.0
    public var stack = 3
    public var barMinutes = 1
    public var profileRange = Range.session
    public var profileFrom: Int64 = 0
    public var profileTo: Int64 = 0
    public var hidden: Set<FlowMarkKind> = []

    public init() {}

    /// Whatever was kept, with anything out of range put back to the usual.
    public static func read(_ data: Data?) -> FlowSettings {
        guard let data, var s = try? JSONDecoder().decode(FlowSettings.self, from: data) else { return FlowSettings() }
        let usual = FlowSettings()
        func fit(_ value: inout Double, _ range: ClosedRange<Double>, _ fallback: Double) { if !value.isFinite || !range.contains(value) { value = fallback } }
        s.venues = Array(Set(s.venues.filter { (0...2).contains($0) })).sorted()
        if s.venues.isEmpty { s.venues = usual.venues }
        if ![1000, 5000, 15000].contains(s.heatRes) { s.heatRes = usual.heatRes }
        if ![1, 5, 15, 60].contains(s.barMinutes) { s.barMinutes = usual.barMinutes }
        if !(-1...2).contains(s.tapeVenue) { s.tapeVenue = -1 }
        if !(1...50).contains(s.stack) { s.stack = usual.stack }
        fit(&s.fixedLo, 0.0001...1e6, usual.fixedLo)
        fit(&s.fixedHi, 0.0001...1e6, usual.fixedHi)
        if s.fixedHi <= s.fixedLo { s.fixedLo = usual.fixedLo; s.fixedHi = usual.fixedHi }
        fit(&s.bubbleMin, 0...1e6, usual.bubbleMin)
        fit(&s.largeLot, 0.0001...1e6, usual.largeLot)
        fit(&s.tapeMin, 0...1e6, usual.tapeMin)
        fit(&s.ratioPct, 100...10_000, usual.ratioPct)
        return s
    }

    /// The bars the profile is worked out from.
    public func profileBars(_ bars: [FlowBar], visible: ClosedRange<Int64>?, now: Int64) -> [FlowBar] {
        let day: Int64 = 86_400_000
        switch profileRange {
        case .session: return bars.filter { $0.t >= now / day * day }
        case .visible: return bars.filter { b in visible.map { b.t + b.d > $0.lowerBound && b.t < $0.upperBound } ?? false }
        case .fixed: return profileTo > profileFrom ? bars.filter { $0.t + $0.d > profileFrom && $0.t < profileTo } : []
        }
    }

    /// Newest first.
    public func tape(_ prints: [FlowPrint], _ meta: FlowMeta, limit: Int = 200) -> [FlowPrint] {
        let least = meta.lots(tapeMin)
        return Array(prints.reversed().lazy.filter { p in
            p.lots >= least && (tapeSide == .all || p.bought == (tapeSide == .buy)) && (tapeVenue < 0 || p.venue == tapeVenue)
        }.prefix(limit))
    }
}

public enum FlowWords {
    public static func unit(_ sym: String) -> String {
        let s = sym.uppercased()
        // Futures are counted in contracts, coins in coins.
        if s.range(of: "^(GC|MGC|SI|ES|MES|NQ|MNQ|YM|MYM|CL|MCL|6E|6B|6A)[FGHJKMNQUVXZ][0-9]{1,2}$", options: .regularExpression) != nil { return "contracts" }
        if s.range(of: "^[A-Z]{3}USDT?$", options: .regularExpression) != nil, !["XAU", "XAG", "EUR", "GBP", "AUD"].contains(String(s.prefix(3))) { return String(s.prefix(3)) }
        return "lots"
    }

    public static func number(_ value: Double, least: Int = 0, most: Int) -> String {
        value.formatted(.number.locale(Locale(identifier: "en_GB")).precision(.fractionLength(least...max(least, most))).rounded(rule: .toNearestOrAwayFromZero))
    }

    public static func size(_ lots: Int, _ meta: FlowMeta) -> String {
        let v = meta.size(lots)
        return number(v, most: v >= 100 ? 0 : v >= 10 ? 1 : v >= 1 ? 2 : 3)
    }
    public static func short(_ lots: Int, _ meta: FlowMeta) -> String {
        let v = meta.size(lots)
        return v == 0 ? "0" : v < 0.01 ? "<0.01" : size(lots, meta)
    }
    public static func signed(_ lots: Int, _ meta: FlowMeta) -> String {
        lots == 0 ? "0" : (lots > 0 ? "+" : "\u{2212}") + size(abs(lots), meta)
    }
    /// Buying and selling told apart by a shape as well as the sign.
    public static func delta(_ lots: Int, _ meta: FlowMeta) -> String {
        lots == 0 ? "0" : (lots > 0 ? "\u{25B2} " : "\u{25BC} ") + signed(lots, meta)
    }

    /// As many decimals as the step between prices needs.
    public static func decimals(tick: Int, pd: Int) -> Int {
        var d = pd, t = tick
        while d > 0, t != 0, t % 10 == 0 { t /= 10; d -= 1 }
        return d
    }

    public static func price(_ value: Double, _ decimals: Int) -> String {
        (value < 0 ? "\u{2212}" : "") + number(abs(value), least: decimals, most: decimals)
    }

    public static func mark(_ m: FlowMark, _ meta: FlowMeta, offset: Double, decimals: Int) -> String {
        func at(_ p: Int) -> String { price(meta.price(p) + offset, decimals) }
        let amount = "\(size(m.lots, meta)) \(unit(meta.sym))", arrow = m.side == 1 ? "\u{25B2} " : m.side == -1 ? "\u{25BC} " : ""
        let did = m.side == 1 ? "bought" : m.side == -1 ? "sold" : "traded"
        let range = m.low != m.high ? "\(at(m.low))\u{2013}\(at(m.high))" : at(m.price)
        let book = m.book == "bid" ? "bid" : m.book == "ask" ? "offer" : "book"
        switch m.kind {
        case .largeLot: return "Large lot: \(arrow)\(amount) \(did) at \(at(m.price))"
        case .sweep: return "Sweep: \(arrow)\(amount) \(did) through \(m.count) levels, \(range)"
        case .stopRun: return "Stop run: \(arrow)\(amount) \(did) through the recent \(m.side == -1 ? "low" : "high"), \(range)"
        case .iceberg: return "Iceberg: \(amount) refilled at \(at(m.price)) (\(m.count) refills on the \(book))"
        case .absorption: return "Absorption: \(amount) \(did) into the \(book) at \(range) with little movement"
        case .pulled: return "Pulled: \(amount) removed from the \(book) at \(at(m.price)) without trading"
        }
    }

    /// How far the exchange's prices were moved to sit on the chart.
    public static func aligned(_ source: String, _ offset: Double?, decimals: Int) -> String {
        guard let offset else { return "Not aligned yet: waiting for your chart\u{2019}s price" }
        let digits = max(1, decimals), sign = offset < 0 ? "\u{2212}" : "+"
        let points = number(abs(offset), least: digits, most: digits)
        let money = "$" + number(abs(offset), least: 2, most: 2), zero = (abs(offset) * 100).rounded() == 0
        let dollars = zero ? money : sign + money
        if source.lowercased().contains("gold") { return "\(source), aligned to spot by \(dollars)" }
        if source.lowercased().hasSuffix("futures order flow") { return "\(source), aligned to your chart by \(Double(points) == 0 ? points : sign + points)" }
        return "Aligned to your chart: \(dollars)"
    }
}

// MARK: - heat

public enum FlowHeatScale {
    /// The sizes the colours run between, in lots.
    public static func range(_ h: FlowHeat, _ s: FlowSettings, _ meta: FlowMeta) -> (lo: Double, hi: Double) {
        if s.fixedScale {
            let lo = Double(meta.lots(s.fixedLo)), hi = Double(meta.lots(s.fixedHi))
            if lo > 0, hi > lo { return (lo, hi) }
        }
        if h.lo > 0, h.hi > h.lo { return (Double(h.lo), Double(h.hi)) }
        // The first seconds after a start have no scale of their own.
        let most = Double(h.q.max() ?? 0)
        return most <= 1 ? (0.5, 1) : (max(1, most * 0.02), most * 0.9)
    }

    /// 0 for the faintest to 1 for the brightest, on a log scale.
    public static func level(_ q: Double, _ lo: Double, _ hi: Double) -> Double {
        q <= lo ? 0 : q >= hi ? 1 : log(q / lo) / log(hi / lo)
    }

    /// Dark blue through grey to yellow: safe for colour-blind eyes, and never
    /// the colours of buying and selling. Parts from 0 to 1.
    public static func colour(_ level: Double) -> (red: Double, green: Double, blue: Double) {
        let stops: [(Double, Double, Double)] = [(0x00, 0x20, 0x4D), (0x00, 0x33, 0x6F), (0x2B, 0x4A, 0x6C), (0x4F, 0x5E, 0x6D), (0x6B, 0x72, 0x73),
                                                 (0x88, 0x86, 0x78), (0xA6, 0x9D, 0x75), (0xC9, 0xB5, 0x67), (0xFE, 0xE8, 0x38)]
        let x = min(1, max(0, level)) * Double(stops.count - 1), i = min(stops.count - 2, Int(x)), f = x - Double(i)
        let a = stops[i], b = stops[i + 1]
        return ((a.0 + (b.0 - a.0) * f) / 255, (a.1 + (b.1 - a.1) * f) / 255, (a.2 + (b.2 - a.2) * f) / 255)
    }

    /// Thin size stays faint.
    public static func alpha(_ level: Double) -> Double { (110 + 145 * min(1, level * 1.6)) / 255 }
}

extension FlowHeatScale {
    /// Every size's colour, from 1 (faintest) to 255; 0 is nothing there.
    private static let table: [UInt32] = [0] + (0..<255).map { i -> UInt32 in
        let level = Double(i) / 254, c = colour(level), a = alpha(level)
        func byte(_ v: Double) -> UInt32 { UInt32((min(1, max(0, v)) * 255).rounded()) }
        // Red first in memory, with the see-through part already multiplied in.
        return byte(c.red * a) | byte(c.green * a) << 8 | byte(c.blue * a) << 16 | byte(a) << 24
    }

    /// The heat as a picture, one dot for each point, top row first.
    public static func picture(_ heat: [FlowHeat], _ meta: FlowMeta, _ s: FlowSettings, _ window: FlowWindow, newest: Int64, centre: Double, offset: Double) -> [UInt32] {
        let w = Int(window.size.width), h = Int(window.size.height)
        guard w > 0, h > 0, w * h <= 16_000_000, !heat.isEmpty else { return [] }
        var dots = [UInt32](repeating: 0, count: w * h)
        let scale = pow(10, Double(meta.pd))
        let wholes = (0..<h).map { (window.price(CGFloat($0) + 0.5, centre) - offset) * scale }
        var i = max(0, FlowStore.index(heat, from: window.time(0, newest)) { $0.t } - 1), last = -1, range = (lo: 0.0, hi: 0.0), k = 0.0
        for x in 0..<w {
            let t = window.time(CGFloat(x) + 0.5, newest)
            while i + 1 < heat.count, heat[i + 1].t <= t { i += 1 }
            let slice = heat[i]
            guard t >= slice.t, t < slice.t + slice.d, slice.tick > 0 else { continue }
            if i != last { range = self.range(slice, s, meta); k = 254 / log(range.hi / range.lo); last = i }
            let logLo = log(range.lo)
            for y in 0..<h {
                let row = ((wholes[y] - Double(slice.p0)) / Double(slice.tick)).rounded(.down)
                guard row >= 0, row < Double(slice.q.count) else { continue }
                let q = Double(slice.q[Int(row)])
                if q > 0 { dots[y * w + x] = table[q <= range.lo ? 1 : q >= range.hi ? 255 : 1 + Int(((log(q) - logLo) * k).rounded())] }
            }
        }
        return dots
    }
}

/// Which times and prices the heat chart shows.
public struct FlowWindow: Equatable {
    /// The time at the right edge; nil while it follows the newest.
    public var end: Int64?
    /// Milliseconds across.
    public var span: Int64 = 600_000
    /// The price in the middle; nil while it follows the market.
    public var middle: Double?
    /// Prices from top to bottom, as a part of the price.
    public var tall = 0.0025
    public var size = CGSize(width: 1, height: 1)

    public init() {}

    public static let spans: ClosedRange<Int64> = 60_000...14_400_000

    public func times(_ newest: Int64) -> ClosedRange<Int64> { let to = end ?? newest + span / 25; return (to - span)...to }
    public func x(_ t: Int64, _ newest: Int64) -> CGFloat { CGFloat(Double(t - times(newest).lowerBound) / Double(max(1, span))) * size.width }
    public func time(_ x: CGFloat, _ newest: Int64) -> Int64 { times(newest).lowerBound + Int64(Double(x / max(1, size.width)) * Double(span)) }
    public func y(_ price: Double, _ centre: Double) -> CGFloat { size.height * CGFloat(0.5 - (price - centre) / max(1e-12, centre * tall)) }
    public func price(_ y: CGFloat, _ centre: Double) -> Double { centre + (0.5 - Double(y / max(1, size.height))) * centre * tall }

    /// Moved by a drag of this many points from where it was.
    public mutating func move(_ by: CGSize, from start: FlowWindow, newest: Int64, centre: Double) {
        let to = start.times(newest).upperBound - Int64(Double(by.width / max(1, size.width)) * Double(span))
        // Back at the newest, it follows again.
        end = to >= newest + span / 25 ? nil : to
        if abs(by.height) > 8 || start.middle != nil { middle = (start.middle ?? centre) + Double(by.height / max(1, size.height)) * centre * tall }
    }

    public mutating func zoom(_ by: Double, from start: FlowWindow) {
        guard by.isFinite, by > 0 else { return }
        span = min(FlowWindow.spans.upperBound, max(FlowWindow.spans.lowerBound, Int64(Double(start.span) / by)))
        tall = min(0.08, max(0.0002, start.tall / by))
    }
}

// MARK: - ladder

/// Why the ladder cannot fill in an order now, and the order when it can.
public struct FlowGate: Equatable {
    public var connected: Bool
    public var aligned: Bool
    /// Seconds since the broker's price; nil with none.
    public var quoteAge: Double?
    public var venuesLive: Bool
    public var replaying: Bool
    public init(connected: Bool, aligned: Bool, quoteAge: Double?, venuesLive: Bool, replaying: Bool) {
        self.connected = connected; self.aligned = aligned; self.quoteAge = quoteAge; self.venuesLive = venuesLive; self.replaying = replaying
    }

    public var reason: String? {
        if replaying { return "Replay is on: the ladder shows the past and cannot trade." }
        if !connected { return "Connect your account to trade from the ladder." }
        guard let quoteAge else { return "No price from your broker for this market yet." }
        if quoteAge > 10 { return "Your broker\u{2019}s price is \(Int(min(quoteAge, 1e9).rounded())) s old. The ladder trades again when it is live." }
        if !venuesLive { return "Order flow is not live. The ladder trades again when an exchange is live." }
        if !aligned { return "Still lining up order-flow prices with your chart. A few seconds more." }
        return nil
    }
}

public enum FlowLadder {
    /// The broker's price for a row, on the broker's own step, or why it cannot be used.
    /// A limit order only: it must wait on the right side of the market.
    public static func price(_ whole: Int, buy: Bool, _ meta: FlowMeta, offset: Double, step: Double, digits: Int, bid: Double, ask: Double) -> Result<Double, ConnectionProblem> {
        let grid = step > 0 ? step : pow(10, -Double(digits)), scale = pow(10, Double(min(12, max(0, digits))))
        let price = (((meta.price(whole) + offset) / grid).rounded() * grid * scale).rounded() / scale
        guard price.isFinite, price > 0 else { return .failure(ConnectionProblem("That price cannot be traded.")) }
        if buy, price >= ask { return .failure(ConnectionProblem("A buy limit must be below the ask (\(FlowWords.price(ask, digits))). Use the order ticket for a market order.")) }
        if !buy, price <= bid { return .failure(ConnectionProblem("A sell limit must be above the bid (\(FlowWords.price(bid, digits))). Use the order ticket for a market order.")) }
        return .success(price)
    }

    /// The broker's name for an order-flow market: the same name, one that adds
    /// to it ("BTCUSD.r"), or the broker's gold for a gold future.
    public static func market(_ sym: String, _ names: [String]) -> String? {
        let want = sym.uppercased()
        let plain = names.map { (name: $0, bare: String($0.uppercased().unicodeScalars.filter { ($0.value >= 65 && $0.value <= 90) || ($0.value >= 48 && $0.value <= 57) })) }
        if let same = plain.first(where: { $0.bare == want }) { return same.name }
        if want.range(of: "^(M?GC([FGHJKMNQUVXZ][0-9]{1,2})?|XAU.*)$", options: .regularExpression) != nil {
            return plain.first { $0.bare.hasPrefix("XAUUSD") || $0.bare == "GOLD" }?.name
        }
        // "US300" is another market, not a longer name for "US30".
        return plain.first { $0.bare.hasPrefix(want) && !($0.bare.dropFirst(want.count).first?.isNumber ?? false) }?.name
    }
}

// MARK: - replay

/// Past frames played again at a chosen speed. Nothing here can trade.
public struct FlowReplay {
    public static let speeds = [1, 2, 5, 10, 30, 60]
    public static let longest: Int64 = 6 * 3_600_000

    public private(set) var store = FlowStore()
    public private(set) var at: Int64
    public private(set) var playing = false
    public var speed = 1
    public let from: Int64
    public let to: Int64
    private let frames: [FlowFrame]
    private let meta: FlowMeta
    private var next = 0

    public init(_ frames: [FlowFrame], _ meta: FlowMeta, from: Int64, to: Int64) {
        self.frames = FlowPast.ordered(frames); self.meta = meta; self.from = from; self.to = to; at = from
        seek(from)
    }

    public var done: Bool { next >= frames.count && at >= to }
    public var progress: Double { to > from ? min(1, Double(at - from) / Double(to - from)) : 1 }

    public mutating func play() { if done { seek(from) }; playing = true }
    public mutating func pause() { playing = false }

    public mutating func seek(_ ms: Int64) {
        store.reset()
        store.push(.meta(meta))
        store.push(.caughtUp)
        next = 0
        at = min(to, max(from, ms))
        feed()
    }

    /// On by this many real milliseconds. A long pause counts as one second.
    public mutating func step(_ ms: Int64) {
        guard playing else { return }
        at = min(to, at + min(1000, max(0, ms)) * Int64(speed))
        feed()
        if at >= to { playing = false }
    }

    private mutating func feed() {
        while next < frames.count, (frames[next].time ?? .min) <= at {
            if frames[next].time != nil { store.push(frames[next]) }
            next += 1
        }
    }
}
