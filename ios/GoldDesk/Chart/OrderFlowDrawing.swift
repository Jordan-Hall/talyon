import DeskKit
import SwiftUI

/// Draws the order-flow pictures. Buying is always ▲ and solid, selling ▼ and
/// a ring or hatched, so nothing depends on colour.
struct OrderFlowDrawing {
    var store: FlowStore
    var meta: FlowMeta
    var settings: FlowSettings
    var offset: Double
    var decimals: Int
    var font: CGFloat

    private func text(_ s: String, _ color: Color = Theme.text, bold: Bool = false, size: CGFloat? = nil) -> Text {
        Text(s).font(.system(size: size ?? font, weight: bold ? .semibold : .regular).monospacedDigit()).foregroundColor(color)
    }
    private func price(_ whole: Int) -> Double { meta.price(whole) + offset }
    private func words(_ whole: Int) -> String { FlowWords.price(price(whole), decimals) }
    private func line(_ ctx: GraphicsContext, _ path: Path, _ color: Color, _ width: CGFloat = 1, dash: [CGFloat] = []) {
        ctx.stroke(path, with: .color(color), style: StrokeStyle(lineWidth: width, dash: dash))
    }
    private func across(_ y: CGFloat, _ from: CGFloat, _ to: CGFloat) -> Path {
        Path { $0.move(to: CGPoint(x: from, y: y)); $0.addLine(to: CGPoint(x: to, y: y)) }
    }

    // MARK: - heat, trades and marks

    static let axis: CGFloat = 76
    static let below: CGFloat = 96

    /// The price in the middle, when the chart follows the market.
    var centre: Double? { store.mid.map { $0 + offset } ?? store.bars.last?.close.map(price) }

    func heat(_ ctx: GraphicsContext, _ size: CGSize, _ window: FlowWindow, newest: Int64, building: [(t: Int64, price: Int)]) {
        guard let centre = window.middle ?? centre else { return }
        let w = window.size.width, h = window.size.height
        var inside = ctx
        inside.clip(to: Path(CGRect(x: 0, y: 0, width: w, height: h)))
        if let image = picture(window, newest, centre) { inside.draw(Image(decorative: image, scale: 1).interpolation(.none), in: CGRect(x: 0, y: 0, width: CGFloat(image.width), height: CGFloat(image.height))) }
        quotes(inside, window, newest, centre)
        bubbles(inside, window, newest, centre)
        if building.count > 1 {
            var path = Path()
            for (i, p) in building.enumerated() {
                let at = CGPoint(x: window.x(p.t, newest), y: window.y(price(p.price), centre))
                if i == 0 { path.move(to: at) } else { path.addLine(to: at) }
            }
            line(inside, path, Theme.text, 1, dash: [2, 3])
        }
        marks(inside, window, newest, centre)
        // Prices and times.
        for i in 0..<6 {
            let y = h * (CGFloat(i) + 0.5) / 6
            ctx.draw(text(FlowWords.price(window.price(y, centre), decimals), Theme.textMuted), at: CGPoint(x: w + 6, y: y), anchor: .leading)
        }
        let columns = max(2, Int(w / 90))
        for i in 0..<columns {
            let x = w * (CGFloat(i) + 0.5) / CGFloat(columns)
            ctx.draw(text(FlowClock.short(window.time(x, newest)), Theme.textMuted), at: CGPoint(x: x, y: h + 9))
        }
        delta(ctx, window, newest, CGRect(x: 0, y: h + 20, width: w, height: max(0, size.height - h - 20)))
    }

    private func picture(_ window: FlowWindow, _ newest: Int64, _ centre: Double) -> CGImage? {
        let dots = FlowHeatScale.picture(store.heat, meta, settings, window, newest: newest, centre: centre, offset: offset)
        let w = Int(window.size.width), h = Int(window.size.height)
        guard dots.count == w * h, w > 0, h > 0, let provider = CGDataProvider(data: dots.withUnsafeBufferPointer { Data(buffer: $0) } as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    private func part<T>(_ items: [T], _ window: FlowWindow, _ newest: Int64, _ at: (T) -> Int64) -> ArraySlice<T> {
        let times = window.times(newest)
        let from = max(0, FlowStore.index(items, from: times.lowerBound, at) - 1), to = min(items.count, FlowStore.index(items, from: times.upperBound, at) + 1)
        return items[from..<max(from, to)]
    }

    private func quotes(_ ctx: GraphicsContext, _ window: FlowWindow, _ newest: Int64, _ centre: Double) {
        let slices = part(store.heat, window, newest) { $0.t }
        for bid in [true, false] {
            var path = Path(), started = false, end: CGPoint?
            for s in slices {
                let p = bid ? s.bid : s.ask
                guard p > 0 else { started = false; continue }
                let y = window.y(price(p), centre), a = CGPoint(x: window.x(s.t, newest), y: y), b = CGPoint(x: window.x(s.t + s.d, newest), y: y)
                if started { path.addLine(to: a) } else { path.move(to: a); started = true }
                path.addLine(to: b)
                end = b
            }
            line(ctx, path, bid ? Theme.up : Theme.down, 1.5, dash: bid ? [] : [5, 4])
            if let end, let s = slices.last {
                ctx.draw(text("\(bid ? "Best bid" : "Best ask") \(words(bid ? s.bid : s.ask))"), at: CGPoint(x: min(end.x, window.size.width) - 4, y: end.y + (bid ? 9 : -9)), anchor: .trailing)
            }
        }
    }

    private func bubbles(_ ctx: GraphicsContext, _ window: FlowWindow, _ newest: Int64, _ centre: Double) {
        for t in part(store.trades, window, newest, { $0.t }) {
            let x = window.x(t.t + t.d / 2, newest)
            for cell in t.cells {
                let size = meta.size(cell.volume)
                guard size >= settings.bubbleMin, size > 0 else { continue }
                // The area grows with what traded.
                let r = CGFloat(max(2.5, min(40, 14 * (size / max(1e-9, settings.largeLot)).squareRoot()))), y = window.y(price(cell.price), centre)
                guard y > -r, y < window.size.height + r else { continue }
                let ring = Path(ellipseIn: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)), bought = cell.buy >= cell.sell
                if bought { ctx.fill(ring, with: .color(Theme.up.opacity(0.55))); line(ctx, ring, Theme.up) } else { line(ctx, ring, Theme.down, max(1.5, min(4, r / 4))) }
                if r >= 7 { ctx.draw(text(bought ? "\u{25B2}" : "\u{25BC}", bought ? Theme.text : Theme.down, bold: true, size: 10), at: CGPoint(x: x, y: y)) }
            }
        }
    }

    private func marks(_ ctx: GraphicsContext, _ window: FlowWindow, _ newest: Int64, _ centre: Double) {
        for m in part(store.marks, window, newest, { $0.t }) where !settings.hidden.contains(m.kind) {
            let at = CGPoint(x: window.x(m.t, newest), y: window.y(price(m.price), centre))
            let color = m.side == 1 ? Theme.up : m.side == -1 ? Theme.down : Theme.text
            let label = "\(m.kind.label)\(m.side == 1 ? " \u{25B2}" : m.side == -1 ? " \u{25BC}" : "")"
            ctx.draw(text(m.kind.glyph, color, bold: true, size: 15), at: at)
            ctx.draw(text(label), at: CGPoint(x: at.x + 10, y: at.y), anchor: .leading)
        }
    }

    /// Bought less sold for each bar, the day's running total, and which side has more waiting.
    private func delta(_ ctx: GraphicsContext, _ window: FlowWindow, _ newest: Int64, _ box: CGRect) {
        guard box.height > 40 else { return }
        let bars = part(store.bars, window, newest) { $0.t }, tall = box.height * 0.68, zero = box.minY + tall / 2
        let most = CGFloat(max(1, bars.map { abs($0.delta) }.max() ?? 1))
        line(ctx, across(zero, 0, box.width), Theme.outline)
        var inside = ctx
        inside.clip(to: Path(box))
        for b in bars {
            let x0 = window.x(b.t, newest), x1 = window.x(b.t + b.d, newest), h = CGFloat(abs(b.delta)) / most * (tall / 2 - 2), wide = max(1, (x1 - x0) * 0.7)
            inside.fill(Path(CGRect(x: (x0 + x1) / 2 - wide / 2, y: b.delta >= 0 ? zero - h : zero, width: wide, height: h)), with: .color(b.delta >= 0 ? Theme.up : Theme.down))
        }
        if let lo = bars.map(\.running).min(), let hi = bars.map(\.running).max(), let last = bars.last {
            var path = Path()
            for (i, b) in bars.enumerated() {
                let at = CGPoint(x: window.x(b.t + b.d / 2, newest), y: box.minY + 4 + CGFloat(hi - b.running) / CGFloat(max(1, hi - lo)) * (tall - 8))
                if i == 0 { path.move(to: at) } else { path.addLine(to: at) }
            }
            line(inside, path, Theme.text, 1.5)
            ctx.draw(text("Running delta \(FlowWords.signed(last.running, meta)) \(FlowWords.unit(meta.sym))"), at: CGPoint(x: box.width - 4, y: box.minY + 8), anchor: .trailing)
        }
        let rest = CGRect(x: 0, y: box.minY + tall + 6, width: box.width, height: box.height - tall - 8)
        line(ctx, across(rest.midY, 0, box.width), Theme.outline)
        var path = Path(), started = false
        for h in part(store.heat, window, newest, { $0.t }) {
            let all = h.bidDepth + h.askDepth, lean = all > 0 ? CGFloat(h.bidDepth - h.askDepth) / CGFloat(all) : 0
            let at = CGPoint(x: window.x(h.t + h.d / 2, newest), y: rest.midY - lean * rest.height / 2)
            if started { path.addLine(to: at) } else { path.move(to: at); started = true }
        }
        line(inside, path, Theme.textMuted)
        ctx.draw(text("Delta: \u{25B2} bought, \u{25BC} sold", Theme.textMuted), at: CGPoint(x: 4, y: box.minY + 8), anchor: .leading)
        ctx.draw(text("Waiting near the price: up is more bids", Theme.textMuted), at: CGPoint(x: 4, y: rest.minY + 4), anchor: .leading)
    }

    /// What is under a press, in words.
    func words(at p: CGPoint, _ window: FlowWindow, newest: Int64) -> String? {
        guard let centre = window.middle ?? centre, p.x < window.size.width, p.y < window.size.height else { return nil }
        var best: (near: CGFloat, words: String)?
        func offer(_ x: CGFloat, _ y: CGFloat, _ reach: CGFloat, _ words: @autoclosure () -> String) {
            let near = hypot(x - p.x, y - p.y)
            if near <= reach, near < best?.near ?? .infinity { best = (near, words()) }
        }
        for m in part(store.marks, window, newest, { $0.t }) where !settings.hidden.contains(m.kind) {
            offer(window.x(m.t, newest), window.y(price(m.price), centre), 22, FlowWords.mark(m, meta, offset: offset, decimals: decimals))
        }
        for t in part(store.trades, window, newest, { $0.t }) {
            for c in t.cells where meta.size(c.volume) >= settings.bubbleMin {
                offer(window.x(t.t + t.d / 2, newest), window.y(price(c.price), centre), 22,
                      "\(c.buy >= c.sell ? "\u{25B2} Mostly bought" : "\u{25BC} Mostly sold"): \(FlowWords.size(c.buy, meta)) bought, \(FlowWords.size(c.sell, meta)) sold \(FlowWords.unit(meta.sym)) at \(words(c.price))")
            }
        }
        return best?.words
    }

    // MARK: - footprint

    /// The newest bars that fit.
    func footprint(_ ctx: GraphicsContext, _ size: CGSize, _ all: [FlowBar]) {
        let both = settings.footprintMode == .bidask || settings.footprintMode == .imbalance
        let wide: CGFloat = both ? 112 : 78, head: CGFloat = 34, axis = OrderFlowDrawing.axis
        let bars = Array(all.suffix(max(0, Int((size.width - axis) / wide))))
        guard let newest = bars.last, let lo = bars.flatMap(\.cells).map(\.price).min(), let hi = bars.flatMap(\.cells).map(\.price).max() else { return }
        let tick = max(1, newest.tick), rows = (hi - lo) / tick + 1, room = size.height - head
        let tall = max(6, min(18, room / CGFloat(rows))), fits = Int(room / tall)
        // The newest price stays in view when they do not all fit.
        let top = rows <= fits ? hi : min(hi, FlowSums.floor(newest.close ?? hi, tick) + fits / 2 * tick)
        func y(_ p: Int) -> CGFloat { head + CGFloat(top - p) / CGFloat(tick) * tall }
        let small = min(12, max(9, tall - 3)), says = tall >= 11
        let most = max(1, bars.flatMap(\.cells).map(\.volume).max() ?? 1), mostDelta = max(1, bars.flatMap(\.cells).map { abs($0.delta) }.max() ?? 1)
        if says {
            var p = top
            while p >= lo, y(p) < size.height { ctx.draw(text(words(p), Theme.textMuted, size: small), at: CGPoint(x: axis - 6, y: y(p) + tall / 2), anchor: .trailing); p -= tick }
        }
        for (i, bar) in bars.enumerated() {
            let x = axis + CGFloat(i) * wide, study = Footprint(bar, ratio: Int(settings.ratioPct), stack: settings.stack)
            ctx.draw(text(FlowClock.short(bar.t)), at: CGPoint(x: x + wide / 2, y: 9))
            ctx.draw(text(FlowWords.delta(bar.delta, meta), bar.delta >= 0 ? Theme.up : Theme.down, bold: true), at: CGPoint(x: x + wide / 2, y: 24))
            for (j, c) in bar.cells.enumerated() {
                let box = CGRect(x: x + 1, y: y(c.price), width: wide - 2, height: tall - 1)
                guard box.maxY >= head, box.minY <= size.height else { continue }
                let mark = settings.footprintMode == .imbalance ? study.marks[j] : 0
                if settings.footprintMode == .delta { ctx.fill(Path(box), with: .color((c.delta >= 0 ? Theme.up : Theme.down).opacity(0.15 + 0.45 * Double(abs(c.delta)) / Double(mostDelta)))) }
                else { ctx.fill(Path(box), with: .color(Theme.accent.opacity(0.06 + 0.4 * Double(c.volume) / Double(most)))) }
                if mark != 0 { line(ctx, Path(box.insetBy(dx: 1, dy: 1)), mark == 1 ? Theme.up : Theme.down, 2) }
                guard says else { continue }
                let label: String
                switch settings.footprintMode {
                case .delta: label = c.delta == 0 ? "0" : (c.delta > 0 ? "+" : "\u{2212}") + FlowWords.short(abs(c.delta), meta)
                case .volume: label = FlowWords.short(c.volume, meta)
                case .bidask, .imbalance:
                    label = "\(mark == -1 ? "\u{25BC}" : "")\(FlowWords.short(c.sell, meta)) \u{00D7} \(FlowWords.short(c.buy, meta))\(mark == 1 ? "\u{25B2}" : "")"
                }
                ctx.draw(text(label, size: small), at: CGPoint(x: box.midX, y: box.midY))
            }
            if let p = study.busiest, y(p) >= head { line(ctx, Path(CGRect(x: x + 1, y: y(p), width: wide - 2, height: tall - 1)), Theme.text, 2) }
            if settings.footprintMode == .imbalance {
                for s in study.stacks {
                    let from = y(s.high), color = s.bought ? Theme.up : Theme.down
                    ctx.fill(Path(CGRect(x: s.bought ? x + wide - 4 : x, y: from, width: 4, height: y(s.low) + tall - from)), with: .color(color))
                    if says, from > head { ctx.draw(text("\(s.bought ? "\u{25B2}" : "\u{25BC}") \(s.levels) in a row", color, bold: true, size: small), at: CGPoint(x: s.bought ? x + wide - 6 : x + 6, y: from - 6), anchor: s.bought ? .trailing : .leading) }
                }
            }
        }
    }

    // MARK: - profile

    func profile(_ ctx: GraphicsContext, _ size: CGSize, _ p: FlowProfile) {
        guard let lo = p.rows.first?.price, let hi = p.rows.last?.price else { return }
        let axis = OrderFlowDrawing.axis, names: CGFloat = 128
        let rows = (hi - lo) / p.tick + 1, tall = max(CGFloat(1), min(16, (size.height - 8) / CGFloat(rows))), wide = max(40, size.width - axis - names)
        let most = CGFloat(max(1, p.rows.map(\.volume).max() ?? 1))
        func y(_ price: Int) -> CGFloat { 4 + CGFloat(hi - price) / CGFloat(p.tick) * tall }
        if let low = p.valueLow, let high = p.valueHigh {
            ctx.fill(Path(CGRect(x: axis, y: y(high), width: size.width - axis, height: y(low) + tall - y(high))), with: .color(Theme.textMuted.opacity(0.15)))
        }
        for r in p.rows {
            let bought = CGFloat(r.buy) / most * wide, sold = CGFloat(r.sell) / most * wide, h = max(1, tall - 1)
            ctx.fill(Path(CGRect(x: axis, y: y(r.price), width: bought, height: h)), with: .color(Theme.up.opacity(0.75)))
            let box = CGRect(x: axis + bought, y: y(r.price), width: sold, height: h)
            guard sold >= 1 else { continue }
            // Selling is hatched as well as another colour.
            var hatch = Path(box), x = box.minX
            while x < box.maxX { hatch.move(to: CGPoint(x: x, y: box.maxY)); hatch.addLine(to: CGPoint(x: min(x + tall, box.maxX), y: box.minY)); x += 4 }
            line(ctx, hatch, Theme.down)
        }
        func name(_ price: Int?, _ words: String, heavy: Bool) {
            guard let price else { return }
            line(ctx, across(y(price) + tall / 2, axis, size.width - names), Theme.text, heavy ? 2.5 : 1, dash: heavy ? [] : [4, 3])
            ctx.draw(text("\(words) \(self.words(price))", bold: heavy), at: CGPoint(x: size.width - names + 4, y: y(price) + tall / 2), anchor: .leading)
        }
        name(p.valueHigh, "Value high", heavy: false)
        name(p.valueLow, "Value low", heavy: false)
        name(p.busiest, "Busiest", heavy: true)
        var price = hi
        let skip = p.tick * max(1, Int((16 / tall).rounded(.up)))
        while price >= lo { ctx.draw(text(words(price), Theme.textMuted), at: CGPoint(x: axis - 6, y: y(price) + tall / 2), anchor: .trailing); price -= skip }
    }
}

/// Times on this device's clock.
enum FlowClock {
    private static func make(_ format: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_GB")
        f.dateFormat = format
        return f
    }
    private static let minutes = make("HH:mm"), exact = make("HH:mm:ss.SSS")
    static func short(_ ms: Int64) -> String { minutes.string(from: Date(timeIntervalSince1970: Double(ms) / 1000)) }
    static func full(_ ms: Int64) -> String { exact.string(from: Date(timeIntervalSince1970: Double(ms) / 1000)) }
}
