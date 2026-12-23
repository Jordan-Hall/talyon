import DeskKit
import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// A line across the chart: the price of a trade, an order, a stop or a target.
struct PlannedLine: Identifiable {
    /// "draft:stop" or "position-7:stop".
    var id: String
    var price: Double
    var label: String
    var color: Color
    var drawing: Bool
    var movable: Bool
    var y: CGFloat = 0
    var tag: CGRect = .zero
}

/// Where everything on one chart is, worked out once for each drawing: the
/// painter and the finger read the same places.
struct ChartPlan {
    var frame: ChartFrame
    var view: ChartViewport
    var scale: ClosedRange<Double>
    var bars: [CoreBar]
    var seconds: Int64
    var live: LiveChart
    /// On the candles, in their order.
    var overlays: [DrawnStudy] = []
    /// In boxes on the candles, and in panes under them.
    var boxed: [(study: DrawnStudy, rect: CGRect)] = []
    var paned: [(study: DrawnStudy, rect: CGRect)] = []
    /// Volume along the bottom or in its own box.
    var volume: CGRect?
    var places: [StudyPlace] = []
    var lines: [PlannedLine] = []
    /// The market laid over this one, and what it is called.
    var compared: CompareLine?
    /// Drawings in their order, with the one being dragged where it is now.
    var drawings: [ChartMarking] = []
    var picked: ChartMarking?
    /// The drawing being made, up to where the pointer is.
    var making: ChartMarking?
    /// The candles a script gives a colour.
    var paints: [Int64: Ink] = [:]
    var tables: [DrawnTable] = []
    /// The first close on screen: percent and "from 100" count from it.
    var base: Double
    var digits: Int
    var font: CGFloat

    @MainActor init(size: CGSize, feed: ChartFeed, live: LiveChart, lines: [PlannedLine], digits: Int, font: CGFloat) {
        var lower = feed.studies.filter { !$0.overlay && $0.problem == nil }
        if live.studyBoxes[DrawnStudy.scriptBox] != nil {
            // Every script that is not on the candles shares the one box.
            let scripts = lower.filter { $0.id.hasPrefix("script:") }
            lower.removeAll { $0.id.hasPrefix("script:") }
            if let box = DrawnStudy.together(scripts) { lower.append(box) }
        }
        let own = lower.filter { live.studyBoxes[$0.id] == nil }
        frame = ChartFrame(size: size, panes: own.map(\.id))
        var view = feed.view
        view.plot = frame.plot
        view.mode = live.scale
        self.view = view
        bars = feed.shown
        seconds = feed.seconds
        let seen = view.visible(bars.count)
        let compared = feed.compared.isEmpty ? nil : CompareLine.of(bars, feed.compared, from: seen.lowerBound)
        self.compared = compared
        scale = view.scale(bars, with: compared.map { [$0.values] } ?? [])
        base = seen.isEmpty ? 0 : bars[seen.lowerBound].close
        self.live = live
        self.digits = digits
        self.font = font
        overlays = feed.studies.filter { $0.overlay && $0.problem == nil }
        for (study, pane) in zip(own, frame.panes) { paned.append((study, pane.rect)) }
        if live.volume == "bottom", live.draws("volume") {
            let rect = (live.volumeBox ?? ChartBox.volume).rect(frame.plot)
            volume = rect
            places.append(StudyPlace(id: "volume", rect: rect, handle: handle("Volume", rect)))
        }
        for study in lower {
            guard let box = live.studyBoxes[study.id] else { continue }
            let rect = box.rect(frame.plot)
            boxed.append((study, rect))
            places.append(StudyPlace(id: study.id, rect: rect, handle: handle(study.title, rect)))
        }
        let drawn = feed.studies.filter { $0.problem == nil }
        for study in drawn { paints.merge(study.paints) { $1 } }
        tables = drawn.flatMap(\.tables)
        self.lines = lines.map(placed)
        guard let key = feed.key, live.shows(.drawings) else { return }
        drawings = live.drawn(on: key.symbol).filter { $0.shows(on: key.timeframe) }.map { feed.moving?.id == $0.id ? feed.moving ?? $0 : $0 }
        picked = feed.picked.flatMap { id in drawings.first { $0.id == id } }
        if let tool = feed.tool {
            var points = feed.points
            if let at = feed.crosshair, at.x < frame.plot.width, at.y < frame.plot.height { points.append(space.point(at, magnet: feed.magnet)) }
            if !points.isEmpty { making = ChartMarking(tool: tool, points: points, id: "making") }
        }
    }

    var space: DrawingSpace { DrawingSpace(view: view, scale: scale, bars: bars, seconds: seconds) }

    private func handle(_ name: String, _ rect: CGRect) -> CGRect {
        CGRect(x: rect.minX, y: min(rect.minY, max(0, frame.plot.height - 44)), width: max(44, ChartText.width(name, font) + 24), height: 44)
    }

    private func placed(_ line: PlannedLine) -> PlannedLine {
        var next = line
        next.y = CGFloat(view.y(line.price, scale))
        let height = font + 8
        next.tag = CGRect(x: 2, y: next.y - height / 2, width: min(frame.plot.width - 4, ChartText.width(line.label, font) + 12), height: height)
        return next
    }

    var held: [HeldLine] {
        lines.filter { $0.y >= -10 && $0.y <= frame.plot.height + 10 }.map { HeldLine(id: $0.id, y: $0.y, tag: $0.tag, drawing: $0.drawing) }
    }

    func x(_ time: Int64) -> CGFloat? {
        ChartMath.place(time, bars, seconds: seconds).map { CGFloat(Double(view.plot.width) - (view.right - $0 - 0.5) * view.barWidth) }
    }
    func y(_ price: Double) -> CGFloat { CGFloat(view.y(price, scale)) }
    func price(_ y: CGFloat) -> Double { view.price(atY: Double(y), scale) }
}

enum ChartText {
    static func width(_ text: String, _ size: CGFloat) -> CGFloat {
        (text as NSString).size(withAttributes: [.font: PlatformFont.monospacedDigitSystemFont(ofSize: size, weight: .medium)]).width.rounded(.up)
    }
}
