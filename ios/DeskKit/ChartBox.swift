import CoreGraphics
import Foundation

/// Where a study sits on the chart, as fractions of the plot, so it keeps its
/// place on any screen. The web and Android have the same maths and read the
/// same saved boxes (web/src/chart/chartBox.ts).
public struct ChartBox: Equatable {
    public var x: Double, y: Double, w: Double, h: Double

    public init(x: Double, y: Double, w: Double, h: Double) { self.x = x; self.y = y; self.w = w; self.h = h }

    /// The strip along the bottom that volume has always had.
    public static let volume = ChartBox(x: 0, y: 0.82, w: 1, h: 0.18)
    public static let least = CGSize(width: 70, height: 40)
    static let snap = 0.02
    /// More than `snap`, or a box on an edge would be pulled straight back to it.
    static let step = 0.05

    /// Where a study lands when it leaves its own pane, clear of `others` already placed.
    public static func first(_ others: Int) -> ChartBox {
        ChartBox(x: 0.3, y: round4(0.06 + Double(others % 4) * 0.18), w: 0.68, h: 0.24)
    }

    public func rect(_ plot: CGSize) -> CGRect {
        CGRect(x: x * Double(plot.width), y: y * Double(plot.height), width: w * Double(plot.width), height: h * Double(plot.height))
    }

    /// Where it is, in words.
    public var words: String {
        func pc(_ v: Double) -> String { "\(Int((v * 100).rounded()))%" }
        return "\(pc(x)) across, \(pc(y)) down, \(pc(w)) wide, \(pc(h)) tall"
    }

    static func round4(_ v: Double) -> Double { (v * 1e4).rounded() / 1e4 }
    private static func clamp(_ v: Double, _ lo: Double, _ hi: Double) -> Double { max(lo, min(hi, v)) }

    /// This box after dragging `grip` by a number of points. It never leaves the plot.
    public func dragged(_ grip: BoxGrip, dx: Double, dy: Double, plot: CGSize) -> ChartBox {
        guard plot.width > 0, plot.height > 0 else { return self }
        let fx = dx / Double(plot.width), fy = dy / Double(plot.height), snap = ChartBox.snap
        if grip == .move {
            var nx = ChartBox.clamp(x + fx, 0, 1 - w), ny = ChartBox.clamp(y + fy, 0, 1 - h)
            if nx < snap { nx = 0 }
            if nx + w > 1 - snap { nx = max(0, 1 - w) }
            if ny < snap { ny = 0 }
            if ny + h > 1 - snap { ny = max(0, 1 - h) }
            return ChartBox(x: ChartBox.round4(nx), y: ChartBox.round4(ny), w: w, h: h)
        }
        let leastW = min(1, Double(ChartBox.least.width / plot.width)), leastH = min(1, Double(ChartBox.least.height / plot.height))
        var left = x, right = x + w, top = y, bottom = y + h
        func near(_ v: Double) -> Double { v < snap ? 0 : v > 1 - snap ? 1 : v }
        if grip.west { left = ChartBox.clamp(near(left + fx), 0, max(0, right - leastW)) }
        if grip.east { right = ChartBox.clamp(near(right + fx), min(1, left + leastW), 1) }
        if grip.north { top = ChartBox.clamp(near(top + fy), 0, max(0, bottom - leastH)) }
        if grip.south { bottom = ChartBox.clamp(near(bottom + fy), min(1, top + leastH), 1) }
        return ChartBox(x: ChartBox.round4(left), y: ChartBox.round4(top), w: ChartBox.round4(right - left), h: ChartBox.round4(bottom - top))
    }

    /// One step, for anyone not dragging. A box on an edge grows and shrinks from its other side.
    public func stepped(_ step: BoxStep, plot: CGSize) -> ChartBox {
        let dx = Double(plot.width) * ChartBox.step, dy = Double(plot.height) * ChartBox.step
        func by(_ grip: BoxGrip, _ x: Double, _ y: Double) -> ChartBox { dragged(grip, dx: x, dy: y, plot: plot) }
        let atRight = x + w > 1 - ChartBox.snap, atBottom = y + h > 1 - ChartBox.snap
        switch step {
        case .left: return by(.move, -dx, 0)
        case .right: return by(.move, dx, 0)
        case .up: return by(.move, 0, -dy)
        case .down: return by(.move, 0, dy)
        case .wider: return atRight ? by(.west, -dx, 0) : by(.east, dx, 0)
        case .narrower: return atRight && x > 0 ? by(.west, dx, 0) : by(.east, -dx, 0)
        case .taller: return atBottom ? by(.north, 0, -dy) : by(.south, 0, dy)
        case .shorter: return atBottom ? by(.north, 0, dy) : by(.south, 0, -dy)
        }
    }

    /// Nil when it is not a box that fits on a chart.
    public static func parse(_ value: Any?) -> ChartBox? {
        guard let o = value as? [String: Any], let x = RawJSON.number(o["x"]), let y = RawJSON.number(o["y"]),
              let w = RawJSON.number(o["w"]), let h = RawJSON.number(o["h"]),
              w > 0, h > 0, x >= 0, y >= 0, x + w <= 1.001, y + h <= 1.001 else { return nil }
        return ChartBox(x: x, y: y, w: w, h: h)
    }

    /// 1, not 1.0: the way the web app writes the same number.
    public var json: [String: Any] {
        ["x": RawJSON.wire(x), "y": RawJSON.wire(y), "w": RawJSON.wire(w), "h": RawJSON.wire(h)]
    }
}

/// What is held: the whole box, or the edges it names.
public struct BoxGrip: Equatable {
    public var west = false, north = false, east = false, south = false

    public static let move = BoxGrip()
    public static let north = BoxGrip(north: true)
    public static let south = BoxGrip(south: true)
    public static let west = BoxGrip(west: true)
    public static let east = BoxGrip(east: true)

    init(west: Bool = false, north: Bool = false, east: Bool = false, south: Bool = false) {
        self.west = west; self.north = north; self.east = east; self.south = south
    }
}

/// A move or a change of size made without dragging.
public enum BoxStep: String, CaseIterable {
    case left = "Move left", right = "Move right", up = "Move up", down = "Move down"
    case wider = "Make wider", narrower = "Make narrower", taller = "Make taller", shorter = "Make shorter"
}

/// A study in a box on the plot, as it was last drawn.
public struct StudyPlace: Equatable {
    public var id: String
    public var rect: CGRect
    /// What a finger holds to move it. Nil when no name is drawn.
    public var handle: CGRect?
    public init(id: String, rect: CGRect, handle: CGRect?) { self.id = id; self.rect = rect; self.handle = handle }
}

public struct BoxGrab: Equatable { public var id: String; public var grip: BoxGrip }

/// The box a finger landed on, or nil when the touch is the chart's own. A box
/// without its handles showing is held only by its name, so the candles under
/// it still pan. `target` is the smallest thing a finger is asked to hit.
public func boxGrab(at p: CGPoint, places: [StudyPlace], selected: String?, chart: CGSize, target: CGFloat = 44) -> BoxGrab? {
    // The last drawn is on top.
    let named = places.last { $0.handle?.contains(p) == true }.map { BoxGrab(id: $0.id, grip: .move) }
    guard let place = places.first(where: { $0.id == selected }) else { return named }
    let r = place.rect
    // An edge reaches past its box, but not over the name of the study next to it.
    if let named, named.id != place.id, !r.contains(p) { return named }
    // Each edge reaches out as far as there is room and in for the rest, but
    // never past a third of the box: the middle is for moving it.
    func inner(_ room: CGFloat, _ size: CGFloat) -> CGFloat { min(target - min(target / 2, max(0, room)), size / 3) }
    let west = inner(r.minX, r.width), east = inner(chart.width - r.maxX, r.width)
    let north = inner(r.minY, r.height), south = inner(chart.height - r.maxY, r.height)
    guard p.x >= r.minX - (target - west), p.x <= r.maxX + (target - east),
          p.y >= r.minY - (target - north), p.y <= r.maxY + (target - south) else { return named }
    return BoxGrab(id: place.id, grip: BoxGrip(west: p.x <= r.minX + west, north: p.y <= r.minY + north,
                                               east: p.x >= r.maxX - east, south: p.y >= r.maxY - south))
}
