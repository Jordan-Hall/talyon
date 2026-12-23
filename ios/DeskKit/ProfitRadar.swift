import Foundation

/// The last turns and breaks the engine found on a market.
public struct MarketTurns: Equatable {
    public struct Break: Equatable { public var time: Int64, kind: String, up: Bool }
    public struct Swing: Equatable { public var time: Int64, price: Double, high: Bool }
    public var breaks: [Break] = []
    public var swings: [Swing] = []
    public init(breaks: [Break] = [], swings: [Swing] = []) { self.breaks = breaks; self.swings = swings }

    /// The engine's `/markup`.
    public static func parse(_ data: Data) throws -> MarketTurns {
        let d = try RawJSON.object(data)
        return MarketTurns(
            breaks: Doc.docs(d["structure"]).map { Break(time: Int64(Doc.num($0["time"])), kind: Doc.str($0["kind"]), up: Doc.isTrue($0["bullish"])) },
            swings: Doc.docs(d["swings"]).map { Swing(time: Int64(Doc.num($0["time"])), price: Doc.num($0["price"]), high: Doc.isTrue($0["high"])) })
    }
}

/// Says when an open trade has something against it: big news minutes away, or
/// the market turning. It only points it out. Nothing changes without a press.
public struct ProfitWarning: Equatable, Identifiable {
    public var ticket: Int64
    public var urgent: Bool
    public var title: String
    public var detail: String
    /// A tighter stop behind the last turn, offered and never set by itself.
    public var stop: Double?
    /// Half of the trade, when it is big enough to halve.
    public var half: Double?
    /// The same warning, whatever minute it says.
    public var id: String

    public static let window: Double = 15 * 60

    public static func find(_ positions: [CorePosition], turns: MarketTurns?, news: [NewsCalendar.Row], spec: CoreSpec, bid: Double, ask: Double, now: Double) -> [ProfitWarning] {
        let soon = news.filter { $0.actual.isEmpty && $0.event.isHigh && $0.event.time >= now && $0.event.time - now <= window }
            .min { $0.event.time < $1.event.time }
        let latest = turns?.breaks.max { $0.time < $1.time }
        return positions.compactMap { p -> ProfitWarning? in
            let side = p.isBuy ? "Buy" : "Sell"
            let stop = tighter(p, turns?.swings ?? [], spec, bid: bid, ask: ask)
            let half = halved(p.volume, spec)
            if let soon {
                let minutes = max(1, Int((soon.event.time - now) / 60))
                return ProfitWarning(ticket: p.ticket, urgent: true, title: "\(soon.event.title) in \(minutes) \(minutes == 1 ? "minute" : "minutes")",
                                     detail: "Big news is close while your \(side) is open.", stop: stop, half: half,
                                     id: "\(p.ticket):\(soon.event.id)")
            }
            guard let latest, latest.time >= p.timeOpen, latest.up != p.isBuy else { return nil }
            let kind = latest.kind.uppercased()
            guard kind.contains("CHOCH") || kind.contains("MSS") else { return nil }
            return ProfitWarning(ticket: p.ticket, urgent: p.net > 0, title: "The market turned \(latest.up ? "\u{25B2} up" : "\u{25BC} down")",
                                 detail: "That is against your \(side), which is \(p.net > 0 ? "in profit" : "not in profit") now.", stop: stop,
                                 half: p.net > 0 ? half : nil, id: "\(p.ticket):\(latest.time)")
        }
    }

    static func halved(_ volume: Double, _ spec: CoreSpec) -> Double? {
        let least = spec.volumeMin > 0 ? spec.volumeMin : 0.01, step = spec.volumeStep > 0 ? spec.volumeStep : least
        guard volume >= least * 2 - 1e-9 else { return nil }
        let half = ((volume / 2 / step) + 1e-9).rounded(.down) * step
        guard half >= least - 1e-9 else { return nil }
        return (half * 1e8).rounded() / 1e8
    }

    /// Three pips behind the last turn, if that is tighter than the stop there
    /// is now and the price has not already gone past it.
    static func tighter(_ p: CorePosition, _ swings: [MarketTurns.Swing], _ spec: CoreSpec, bid: Double, ask: Double) -> Double? {
        guard let swing = swings.filter({ $0.high != p.isBuy && $0.price > 0 }).max(by: { $0.time < $1.time }) else { return nil }
        let room = (spec.pipSize > 0 ? spec.pipSize : 0.1) * 3, tick = spec.tickSize > 0 ? spec.tickSize : 0.01
        let raw = p.isBuy ? swing.price - room : swing.price + room
        let tens = pow(10, Double(spec.digits)), price = ((raw / tick).rounded() * tick * tens).rounded() / tens
        guard p.sl <= 0 || (p.isBuy ? price > p.sl + tick : price < p.sl - tick) else { return nil }
        guard p.isBuy ? bid > 0 && price < bid : ask > 0 && price > ask else { return nil }
        return abs(price - p.priceOpen) < p.priceOpen * 0.25 ? price : nil
    }
}
