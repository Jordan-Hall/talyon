import DeskKit
import SwiftUI

/// A small chart of candles that do not change: a training drill, or the
/// review of a closed trade. The trading chart is `ChartPane`.
struct BarsChart: View {
    struct Level: Equatable { var price: Double, label: String, color: Color, dashed = false }
    /// A shape at one candle: up, down or a dot, with its words.
    struct Mark: Equatable {
        enum Shape { case up, down, dot }
        var index: Int, price: Double, shape: Shape, label: String, color: Color
    }
    /// A line over part of the chart: a level while it holds, or the break of one.
    struct Span: Equatable {
        var from: Int
        /// The candle it ends on; to the right edge when nil.
        var to: Int?
        var price: Double
        var label: String
        var color: Color
        var dashed = false
        var faded = false
        /// A ring where it ends, for a level that was swept.
        var ring = false
        var above = true
        /// The words sit at its middle, not its end.
        var middle = false
    }
    /// A block from one candle to the right edge.
    struct Zone: Equatable { var from: Int, top: Double, bottom: Double, label: String, color: Color }

    var bars: [CoreBar]
    var digits: Int
    var levels: [Level] = []
    var marks: [Mark] = []
    /// Lines through the candles; nan where there is none.
    var lines: [(values: [Double], color: Color)] = []
    var spans: [Span] = []
    var zones: [Zone] = []
    /// In place of the candles' own range, so that a hidden future does not move the scale.
    var words: String
    var press: ((Double) -> Void)?

    private var scale: ClosedRange<Double> {
        let prices = levels.map(\.price) + marks.map(\.price)
        var low = min(bars.map(\.low).min() ?? 0, prices.min() ?? .infinity), high = max(bars.map(\.high).max() ?? 1, prices.max() ?? -.infinity)
        // A level far from the candles would flatten them, so it is left off.
        let reach = (high - low) * 0.75, near = spans.map(\.price).filter { $0 >= low - reach && $0 <= high + reach }
        low = min(low, near.min() ?? low); high = max(high, near.max() ?? high)
        let room = max((high - low) * 0.06, 0.0001)
        return (low - room)...(high + room)
    }

    private static let axis: CGFloat = 62, foot: CGFloat = 18

    var body: some View {
        GeometryReader { box in
            let range = scale, plot = CGSize(width: max(1, box.size.width - Self.axis), height: max(1, box.size.height - Self.foot))
            Canvas { ctx, _ in draw(&ctx, plot, range) }
                .contentShape(Rectangle())
                .gesture(SpatialTapGesture().onEnded { tap in
                    guard let press, tap.location.x <= plot.width, tap.location.y <= plot.height else { return }
                    press(range.upperBound - Double(tap.location.y / plot.height) * (range.upperBound - range.lowerBound))
                })
        }
        .background(Theme.background)
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.control))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
        .accessibilityElement()
        .accessibilityLabel(words)
    }

    private func draw(_ ctx: inout GraphicsContext, _ plot: CGSize, _ range: ClosedRange<Double>) {
        guard !bars.isEmpty else { return }
        let span = range.upperBound - range.lowerBound, slot = plot.width / CGFloat(bars.count + 2)
        let x: (Int) -> CGFloat = { (CGFloat($0) + 0.5) * slot }
        let y: (Double) -> CGFloat = { CGFloat((range.upperBound - $0) / span) * plot.height }
        for i in 0...4 {
            let price = range.lowerBound + span * Double(i) / 4, at = y(price)
            ctx.stroke(Path { $0.move(to: CGPoint(x: 0, y: at)); $0.addLine(to: CGPoint(x: plot.width, y: at)) }, with: .color(Theme.outline.opacity(0.5)), lineWidth: 0.5)
            if i > 0, i < 4 { ctx.draw(small(Format.price(price, digits: digits), Theme.textMuted), at: CGPoint(x: plot.width + 4, y: at), anchor: .leading) }
        }
        for i in [0, bars.count / 2, bars.count - 1] where bars.count > 2 {
            ctx.draw(small(Self.time.string(from: Date(timeIntervalSince1970: TimeInterval(bars[i].time))), Theme.textMuted),
                     at: CGPoint(x: x(i), y: plot.height + 9), anchor: i == 0 ? .leading : i == bars.count - 1 ? .trailing : .center)
        }
        let place = Place(slot: slot, plot: plot, range: range)
        for zone in zones { fill(zone, &ctx, place) }
        for (i, bar) in bars.enumerated() {
            // Hollow is up and solid is down: the colour is not the only sign.
            let up = bar.close >= bar.open, color = up ? Theme.up : Theme.down
            let top = y(max(bar.open, bar.close)), bottom = y(min(bar.open, bar.close)), w = max(1, slot * 0.66)
            let body = CGRect(x: x(i) - w / 2, y: top, width: w, height: max(1, bottom - top))
            ctx.stroke(Path { $0.move(to: CGPoint(x: x(i), y: y(bar.high))); $0.addLine(to: CGPoint(x: x(i), y: top)); $0.move(to: CGPoint(x: x(i), y: bottom)); $0.addLine(to: CGPoint(x: x(i), y: y(bar.low))) }, with: .color(color), lineWidth: 1)
            if up, w > 3 { ctx.stroke(Path(body), with: .color(color), lineWidth: 1) } else { ctx.fill(Path(body), with: .color(color)) }
        }
        for line in lines {
            var path = Path(), drawing = false
            for (i, v) in line.values.prefix(bars.count).enumerated() {
                guard v.isFinite, range.contains(v) else { drawing = false; continue }
                if drawing { path.addLine(to: CGPoint(x: x(i), y: y(v))) } else { path.move(to: CGPoint(x: x(i), y: y(v))); drawing = true }
            }
            ctx.stroke(path, with: .color(line.color), lineWidth: 1.5)
        }
        for span in spans { stroke(span, &ctx, place) }
        // Where words already are, so that no two sit on each other.
        var taken: [CGRect] = []
        for level in levels {
            let at = y(level.price)
            taken.append(CGRect(x: 0, y: at - 14, width: 60, height: 14))
            ctx.stroke(Path { $0.move(to: CGPoint(x: 0, y: at)); $0.addLine(to: CGPoint(x: plot.width, y: at)) }, with: .color(level.color), style: StrokeStyle(lineWidth: 1.5, dash: level.dashed ? [5, 4] : []))
            ctx.draw(small(level.label, level.color), at: CGPoint(x: 4, y: at - 7), anchor: .leading)
            ctx.draw(small(Format.price(level.price, digits: digits), level.color), at: CGPoint(x: plot.width + 4, y: at), anchor: .leading)
        }
        for mark in marks where bars.indices.contains(mark.index) {
            let at = CGPoint(x: x(mark.index), y: y(mark.price)), size: CGFloat = 5
            let shape = Path { p in
                switch mark.shape {
                case .up: p.addLines([CGPoint(x: at.x, y: at.y), CGPoint(x: at.x - size, y: at.y + size * 1.8), CGPoint(x: at.x + size, y: at.y + size * 1.8)]); p.closeSubpath()
                case .down: p.addLines([CGPoint(x: at.x, y: at.y), CGPoint(x: at.x - size, y: at.y - size * 1.8), CGPoint(x: at.x + size, y: at.y - size * 1.8)]); p.closeSubpath()
                case .dot: p.addEllipse(in: CGRect(x: at.x - size, y: at.y - size, width: size * 2, height: size * 2))
                }
            }
            ctx.fill(shape, with: .color(mark.color))
            ctx.stroke(shape, with: .color(Theme.background), lineWidth: 1)
            let below = mark.shape == .up, late = mark.index > bars.count * 2 / 3
            taken.append(CGRect(x: late ? at.x - 50 : at.x - 6, y: below ? at.y : at.y - 26, width: 56, height: 26))
            ctx.draw(small(mark.label, mark.color), at: CGPoint(x: at.x + (late ? -4 : 4), y: at.y + (below ? 18 : -18)), anchor: late ? .trailing : .leading)
        }
        for span in spans { name(span, &ctx, place, &taken) }
        for zone in zones where range.contains(zone.top) && !zone.label.isEmpty {
            write(zone.label, zone.color, at: CGPoint(x: place.x(max(0, zone.from)) + 2, y: place.y(zone.top) + 1), &ctx, place, &taken)
        }
    }

    /// Where a candle and a price are on the plot.
    private struct Place {
        var slot: CGFloat, plot: CGSize, range: ClosedRange<Double>
        func x(_ i: Int) -> CGFloat { (CGFloat(i) + 0.5) * slot }
        func y(_ price: Double) -> CGFloat { CGFloat((range.upperBound - price) / (range.upperBound - range.lowerBound)) * plot.height }
        /// Where a line starts and ends; nil when none of it is on the plot.
        func ends(_ span: Span) -> (from: CGFloat, to: CGFloat)? {
            guard range.contains(span.price) else { return nil }
            let from = max(0, x(span.from)), to = span.to.map { min(plot.width, x($0)) } ?? plot.width
            return to >= from ? (from: from, to: to) : nil
        }
    }

    private func fill(_ zone: Zone, _ ctx: inout GraphicsContext, _ place: Place) {
        let top = min(zone.top, place.range.upperBound), bottom = max(zone.bottom, place.range.lowerBound)
        guard top >= bottom else { return }
        let left = max(0, place.x(zone.from)), y = place.y(top)
        let box = CGRect(x: left, y: y, width: max(1, place.plot.width - left), height: max(1, place.y(bottom) - y))
        ctx.fill(Path(box), with: .color(zone.color.opacity(0.1)))
    }

    private func stroke(_ span: Span, _ ctx: inout GraphicsContext, _ place: Place) {
        guard let ends = place.ends(span) else { return }
        let y = place.y(span.price), color = span.color.opacity(span.faded ? 0.35 : 1)
        var line = Path()
        line.move(to: CGPoint(x: ends.from, y: y))
        line.addLine(to: CGPoint(x: ends.to, y: y))
        ctx.stroke(line, with: .color(color), style: StrokeStyle(lineWidth: 1.2, dash: span.dashed ? [5, 4] : []))
        if span.ring {
            ctx.stroke(Path(ellipseIn: CGRect(x: ends.to - 3.5, y: y - 3.5, width: 7, height: 7)), with: .color(color), lineWidth: 1.6)
        }
    }

    /// A line's words, beside it: on its other side when the first is taken, else left out.
    private func name(_ span: Span, _ ctx: inout GraphicsContext, _ place: Place, _ taken: inout [CGRect]) {
        guard !span.label.isEmpty, let ends = place.ends(span) else { return }
        let wide = ctx.resolve(small(span.label, span.color)).measure(in: place.plot)
        let left = span.middle ? (ends.from + ends.to - wide.width) / 2 : ends.to - wide.width - 8
        let x = max(4, min(left, place.plot.width - wide.width - 2)), y = place.y(span.price)
        let over = y - wide.height - 3, under = y + 3
        for top in span.above ? [over, under] : [under, over] {
            if write(span.label, span.color.opacity(span.faded ? 0.5 : 1), at: CGPoint(x: x, y: top), &ctx, place, &taken) { return }
        }
    }

    /// Writes words with their top left here, unless they would sit on others or off the plot.
    @discardableResult
    private func write(_ words: String, _ color: Color, at: CGPoint, _ ctx: inout GraphicsContext, _ place: Place, _ taken: inout [CGRect]) -> Bool {
        let text = ctx.resolve(small(words, color))
        let box = CGRect(origin: at, size: text.measure(in: place.plot))
        guard box.minY >= 0, box.maxY <= place.plot.height, !taken.contains(where: { $0.intersects(box) }) else { return false }
        taken.append(box)
        ctx.draw(text, at: at, anchor: .topLeading)
        return true
    }

    private func small(_ text: String, _ color: Color) -> Text { Text(text).font(.system(size: 10, weight: .medium).monospacedDigit()).foregroundColor(color) }

    private static let time: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_GB"); f.timeZone = TimeZone(identifier: "UTC"); f.dateFormat = "d MMM HH:mm"
        return f
    }()
}
