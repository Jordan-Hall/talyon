import CoreGraphics
import Foundation

/// One turn of a mouse wheel, or a movement of two fingers on a trackpad.
/// `dx` and `dy` are what macOS reports: positive when the page would move
/// right or down.
public struct WheelMove: Equatable {
    public var dx: Double, dy: Double
    /// Points from a trackpad; otherwise the clicks of a wheel.
    public var precise: Bool
    /// The page still rolling after the fingers have left.
    public var coasting: Bool
    public var shift: Bool
    public init(dx: Double, dy: Double, precise: Bool, coasting: Bool = false, shift: Bool = false) {
        self.dx = dx; self.dy = dy; self.precise = precise; self.coasting = coasting; self.shift = shift
    }
}

extension ChartViewport {
    /// The view after a wheel move with the pointer at `p`. Sideways moves
    /// through time; up and down zooms round the pointer, or stretches the
    /// prices when it is over them.
    public func wheeled(_ move: WheelMove, at p: CGPoint, scale: ClosedRange<Double>, count: Int) -> ChartViewport {
        // A click of a wheel is worth this many points of a trackpad.
        let unit = move.precise ? 1.0 : 30.0
        var dx = move.dx * unit, dy = move.dy * unit
        if move.shift, dx == 0 { dx = dy; dy = 0 }
        if abs(dx) > abs(dy) { return panned(dx: dx, dy: 0, count: count) }
        // Coasting is for moving; a zoom stops when the fingers do.
        guard dy != 0, !move.coasting else { return self }
        if p.x >= plot.width { return stretchedPrice(dy: -dy, from: scale) }
        return zoomed(by: exp(min(max(dy, -240), 240) * 0.0035), at: Double(p.x), count: count)
    }
}

/// What the pointer turns into over a part of the chart.
public enum PointerShape: Equatable { case cross, hand, sideways, upDown }

public func pointerShape(_ target: ChartTarget) -> PointerShape {
    switch target {
    case .plot, .pane: return .cross
    case .priceAxis, .line: return .upDown
    case .timeAxis: return .sideways
    case let .box(grab):
        if grab.grip == .move { return .hand }
        // macOS has no pointer for a corner that every version can show.
        if grab.grip.north || grab.grip.south { return grab.grip.east || grab.grip.west ? .hand : .upDown }
        return .sideways
    }
}

/// What a key does on a chart. Arrows move the box that is chosen, or the candles.
public enum ChartKey: Equatable {
    case step(BoxStep), pan(Double), zoom(Double), latest, putAway, delete

    public enum Press { case left, right, up, down, home, escape, delete }

    public static func read(_ press: Press, shift: Bool, box: Bool) -> ChartKey? {
        if box {
            switch (press, shift) {
            case (.left, false): return .step(.left)
            case (.right, false): return .step(.right)
            case (.up, false): return .step(.up)
            case (.down, false): return .step(.down)
            case (.left, true): return .step(.narrower)
            case (.right, true): return .step(.wider)
            case (.up, true): return .step(.shorter)
            case (.down, true): return .step(.taller)
            default: break
            }
        }
        switch press {
        case .left: return .pan(shift ? 0.8 : 0.1)
        case .right: return .pan(shift ? -0.8 : -0.1)
        case .up: return .zoom(1.2)
        case .down: return .zoom(1 / 1.2)
        case .home: return .latest
        case .escape: return .putAway
        case .delete: return .delete
        }
    }
}

/// Windows that follow each other's market. The letter is always shown with
/// the colour, so the colour is never the only way to tell them apart.
public enum LinkGroup: String, CaseIterable, Codable {
    case none, a, b, c
    public var label: String { self == .none ? "Not linked" : "Group \(rawValue.uppercased())" }
}

public struct LinkedMarket: Equatable {
    public var group: LinkGroup
    public var market: String
    public var timeframe: String
    /// The window that changed it.
    public var from: String
    public init(group: LinkGroup, market: String, timeframe: String, from: String) {
        self.group = group; self.market = market; self.timeframe = timeframe; self.from = from
    }

    /// Whether another window should go there.
    public func moves(_ window: String, in group: LinkGroup) -> Bool { group != .none && group == self.group && window != from }
}
