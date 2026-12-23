import CoreGraphics
import Foundation

/// Where the parts of one chart are: the candles, studies in panes of their
/// own under them, the prices on the right and the times along the bottom.
public struct ChartFrame: Equatable {
    public struct Pane: Equatable { public var id: String; public var rect: CGRect }

    public static let axis: CGFloat = 60
    public static let foot: CGFloat = 24

    public var size: CGSize
    public var plot: CGSize
    public var panes: [Pane]

    public init(size: CGSize, panes ids: [String]) {
        self.size = size
        let width = max(0, size.width - ChartFrame.axis), height = max(0, size.height - ChartFrame.foot)
        // The candles keep at least half.
        let share = ids.isEmpty ? 0 : min(100, height * 0.22, height * 0.5 / CGFloat(ids.count))
        plot = CGSize(width: width, height: height - share * CGFloat(ids.count))
        let top = plot.height
        panes = ids.enumerated().map { i, id in
            Pane(id: id, rect: CGRect(x: 0, y: top + share * CGFloat(i), width: width, height: share))
        }
    }
}

/// A line on the chart that can be dragged.
public struct HeldLine: Equatable {
    public var id: String
    public var y: CGFloat
    /// Its name on the left: the easy place to hold it.
    public var tag: CGRect
    /// One being drawn now is held anywhere along it.
    public var drawing: Bool
    public init(id: String, y: CGFloat, tag: CGRect, drawing: Bool) { self.id = id; self.y = y; self.tag = tag; self.drawing = drawing }
}

/// What a finger came down on. It is decided once: a drag never changes its mind.
public enum ChartTarget: Equatable {
    case box(BoxGrab), line(String), priceAxis, timeAxis, pane(String), plot
}

public func chartTarget(at p: CGPoint, frame: ChartFrame, lines: [HeldLine], places: [StudyPlace], selected: String?, reach: CGFloat = 22) -> ChartTarget {
    let half = reach, whole = reach * 2
    let drawn = lines.filter(\.drawing).filter { abs($0.y - p.y) <= half && p.x < frame.plot.width }.min { abs($0.y - p.y) < abs($1.y - p.y) }
    if let drawn { return .line(drawn.id) }
    if let grab = boxGrab(at: p, places: places, selected: selected, chart: frame.plot, target: whole) { return .box(grab) }
    // Drawn 24 points high, held at 44.
    if p.y >= frame.size.height - max(whole, ChartFrame.foot) && p.x < frame.plot.width { return .timeAxis }
    if p.x >= frame.plot.width { return p.y <= frame.plot.height ? .priceAxis : .timeAxis }
    let held = lines.filter { $0.tag.insetBy(dx: 0, dy: -max(0, (whole - $0.tag.height) / 2)).contains(p) || abs($0.y - p.y) <= min(8, half) }
        .min { abs($0.y - p.y) < abs($1.y - p.y) }
    if let held { return .line(held.id) }
    if let pane = frame.panes.first(where: { $0.rect.contains(p) }) { return .pane(pane.id) }
    return .plot
}

/// Where a panel opens for a tap: beside the finger, never under it, and whole on the chart.
public func panelOrigin(tap: CGPoint, panel: CGSize, chart: CGSize) -> CGPoint {
    let gap: CGFloat = 24, edge: CGFloat = 8
    let right = tap.x + gap, left = tap.x - gap - panel.width
    let x: CGFloat
    if right + panel.width <= chart.width - edge { x = right } else if left >= edge { x = left } else { x = max(edge, (chart.width - panel.width) / 2) }
    let beside = right + panel.width <= chart.width - edge || left >= edge
    var y = tap.y - panel.height / 2
    if !beside {
        // No room at either side: above the finger, or below it.
        y = tap.y - gap - panel.height >= edge ? tap.y - gap - panel.height : tap.y + gap
    }
    return CGPoint(x: x, y: min(max(y, edge), max(edge, chart.height - panel.height - edge)))
}

/// Lines of a trade the broker already has, being moved. Nothing is sent until Apply.
public struct TradeLineChange: Equatable {
    public var trade: ManagedTrade
    public var entry: Double
    public var sl: Double
    public var tp: Double

    public init(_ trade: ManagedTrade) { self.trade = trade; entry = trade.entry; sl = trade.sl; tp = trade.tp }

    public var isChanged: Bool { entry != trade.entry || sl != trade.sl || tp != trade.tp }

    /// Whether a line can be dragged at all: a filled entry is history.
    public static func canMove(_ trade: ManagedTrade, _ line: OrderLine) -> Bool {
        trade.editablePending && (line != .entry || trade.pending)
    }

    public func price(_ line: OrderLine) -> Double {
        switch line {
        case .entry: return entry
        case .stop: return sl
        case .target: return tp
        }
    }

    public func moved(_ line: OrderLine, to price: Double, digits: Int) -> TradeLineChange {
        guard TradeLineChange.canMove(trade, line), price > 0 else { return self }
        var next = self
        let p = ChartOrder.at(price, digits)
        switch line {
        case .entry: next.entry = p
        case .stop: next.sl = p
        case .target: next.tp = p
        }
        return next
    }

    /// With a stop or target where there was none, ready to be dragged.
    public func adding(_ line: OrderLine, now: Double, range: Double, digits: Int) -> TradeLineChange {
        guard line != .entry, price(line) == 0 else { return self }
        // From the price now for an open trade, so it starts on the side it has to be.
        let from = trade.pending || now <= 0 ? entry : now
        let way: Double = trade.buy == (line == .target) ? 1 : -1
        return moved(line, to: from + way * range * (line == .stop ? 0.1 : 0.2), digits: digits)
    }

    public var operation: TradeOperation { .edit(sl: sl, tp: tp, entry: trade.pending ? entry : nil) }

    /// "Stop 2,640.00 to 2,645.00"
    public func words(digits: Int) -> String {
        func part(_ name: String, _ was: Double, _ now: Double) -> String? {
            guard was != now else { return nil }
            return was == 0 ? "\(name) at \(Format.price(now, digits: digits))" : "\(name) \(Format.price(was, digits: digits)) to \(Format.price(now, digits: digits))"
        }
        return [part("Entry", trade.entry, entry), part("Stop", trade.sl, sl), part("Target", trade.tp, tp)].compactMap { $0 }.joined(separator: ", ")
    }

    /// Why it cannot be sent as it is, or nil.
    public func problem(bid: Double, ask: Double) -> String? {
        guard bid > 0, ask > 0 else { return "Waiting for a live price." }
        if trade.pending {
            let stop = trade.direction.hasSuffix("stop")
            if entry != trade.entry, ChartOrder.kindAt(buy: trade.buy, price: entry, bid: bid, ask: ask) != (stop ? "stop" : "limit") {
                let above = trade.buy == stop
                return "This \(Format.direction(trade.direction).lowercased()) must stay \(above ? "above" : "below") the price."
            }
        }
        let from = trade.pending ? entry : (trade.buy ? bid : ask)
        let level = trade.pending ? "the entry" : "the price now"
        if sl > 0, sl != trade.sl || entry != trade.entry, (trade.buy ? sl >= from : sl <= from) {
            return "The stop must be \(trade.buy ? "below" : "above") \(level)."
        }
        if tp > 0, tp != trade.tp || entry != trade.entry, (trade.buy ? tp <= from : tp >= from) {
            return "The target must be \(trade.buy ? "above" : "below") \(level)."
        }
        return nil
    }
}
