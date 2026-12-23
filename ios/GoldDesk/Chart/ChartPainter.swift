import DeskKit
import SwiftUI

/// Draws one chart. Colour only repeats what shape says: a rising candle is
/// hollow and a falling one filled, and every line has its name.
struct ChartPainter {
    var plan: ChartPlan
    var quote: CoreTick?
    var fresh: Bool
    var nowMs: Int64
    /// The broker's clock, for the times along the bottom.
    var offset: Int64?
    var selected: String?
    var crosshair: CGPoint?
    /// The colour of the drawing being made.
    var ink = ChartMarking.colours[0].hex
    var alerts: [PriceAlert] = []
    /// What one pip is on this market; 0 when it is not known.
    var pip = 0.0
    /// The market laid over this one.
    var compareName = ""
    /// A point under a finger, shown again bigger where the finger is not.
    var lens: CGPoint?
    /// The moment under the pointer on another chart.
    var linked: Int64?

    /// How each line of a study looks, in turn: told apart by dashes as well as colour.
    private static let looks: [(color: Color, dash: [CGFloat])] = [
        (Theme.accent, []), (Theme.text, []), (Theme.textMuted, []), (Theme.accent, [6, 3]), (Theme.text, [6, 3]), (Theme.textMuted, [2, 3]),
    ]

    private var plot: CGRect { CGRect(origin: .zero, size: plan.frame.plot) }
    private var shown: Range<Int> { plan.view.visible(plan.bars.count) }
    private var axisX: CGFloat { plan.frame.plot.width }

    func draw(_ ctx: GraphicsContext) {
        drawGrid(ctx)
        var inside = ctx
        inside.clip(to: Path(plot))
        drawBands(inside)
        drawProfile(inside)
        if plan.live.style == .tpo { drawTimeAtPrice(inside) }
        if let rect = plan.volume { drawVolume(ctx, rect) }
        drawZones(inside)
        drawCandles(inside)
        drawOverlays(inside)
        drawCompared(inside)
        drawDrawings(inside)
        for item in plan.boxed { drawLower(ctx, item.study, item.rect, boxed: true) }
        for item in plan.paned { drawLower(ctx, item.study, item.rect, boxed: false) }
        drawAlerts(ctx)
        drawQuotes(ctx)
        for line in plan.lines { drawLine(ctx, line) }
        drawLegend(inside)
        drawTables(inside)
        drawHandles(ctx)
        drawCrosshair(ctx)
        if let lens { drawLens(ctx, lens) }
    }

    // MARK: - small helpers

    private func words(_ text: String, _ color: Color = Theme.textMuted, bold: Bool = false) -> Text {
        Text(text).font(.system(size: plan.font, weight: bold ? .semibold : .medium).monospacedDigit()).foregroundColor(color)
    }
    private func stroke(_ ctx: GraphicsContext, from a: CGPoint, to b: CGPoint, _ color: Color, width: CGFloat = 1, dash: [CGFloat] = []) {
        var path = Path()
        path.move(to: a)
        path.addLine(to: b)
        ctx.stroke(path, with: .color(color), style: StrokeStyle(lineWidth: width, dash: dash))
    }
    private func color(_ ink: Ink?, _ fallback: Color) -> Color {
        guard let ink else { return fallback }
        return Color(platform: PlatformColor(rgb: ink.rgb)).opacity(ink.alpha)
    }
    private func barX(_ i: Int) -> CGFloat { CGFloat(plan.view.x(i)) }
    private func text(_ price: Double) -> String { Format.price(price, digits: plan.digits) }
    /// The same price as the scale at the side says it.
    private func axisText(_ price: Double) -> String { plan.live.scale.words(price, base: plan.base, digits: plan.digits) }

    // MARK: - axes

    private func drawGrid(_ ctx: GraphicsContext) {
        let grid = plan.live.shows(.grid)
        let rows = max(2, Int(plan.frame.plot.height / 56))
        for price in plan.live.scale.ticks(plan.scale, base: plan.base, lines: rows) {
            let y = plan.y(price)
            if grid { stroke(ctx, from: CGPoint(x: 0, y: y), to: CGPoint(x: axisX, y: y), Theme.outline.opacity(0.6), width: 0.5) }
            if y > 8 && y < plan.frame.plot.height - 6 { ctx.draw(words(axisText(price)), at: CGPoint(x: axisX + 5, y: y), anchor: .leading) }
        }
        stroke(ctx, from: CGPoint(x: axisX, y: 0), to: CGPoint(x: axisX, y: plan.frame.size.height - ChartFrame.foot), Theme.outline)
        let foot = plan.frame.size.height - ChartFrame.foot
        stroke(ctx, from: CGPoint(x: 0, y: foot), to: CGPoint(x: plan.frame.size.width, y: foot), Theme.outline)
        drawTimes(ctx, foot: foot, grid: grid)
    }

    private func drawTimes(_ ctx: GraphicsContext, foot: CGFloat, grid: Bool) {
        guard !plan.bars.isEmpty else { return }
        let wanted = 76 / plan.view.barWidth * Double(plan.seconds)
        let step = ChartMath.niceTimeStep(wanted, bar: plan.seconds), shift = offset ?? 0
        var lastX = -CGFloat.infinity
        for i in shown {
            let t = plan.bars[i].time + shift
            let before = i > 0 ? plan.bars[i - 1].time + shift : t - plan.seconds
            guard t / step != before / step else { continue }
            let x = barX(i)
            guard x - lastX > 56, x > 20, x < axisX - 16 else { continue }
            lastX = x
            if grid { stroke(ctx, from: CGPoint(x: x, y: 0), to: CGPoint(x: x, y: foot), Theme.outline.opacity(0.6), width: 0.5) }
            let newDay = t / 86_400 != before / 86_400
            let pattern = step >= 86_400 || newDay ? "d MMM" : "HH:mm"
            ctx.draw(words(Format.brokerTime(plan.bars[i].time, offsetSeconds: offset, pattern: pattern)), at: CGPoint(x: x, y: foot + ChartFrame.foot / 2))
        }
    }

    // MARK: - candles and volume

    private func drawCandles(_ whole: GraphicsContext) {
        if plan.live.style.isLine { drawCloses(whole); return }
        var ctx = whole
        if plan.live.style == .tpo { ctx.opacity = 0.45 }
        let width = max(1, CGFloat(plan.view.barWidth) * 0.7)
        for i in shown {
            let b = plan.bars[i], up = b.close >= b.open
            let color = self.color(plan.paints[b.time], up ? Theme.up : Theme.down), x = barX(i)
            // On an upside down scale the high is the lower end.
            let a = plan.y(b.open), z = plan.y(b.close), h = plan.y(b.high), l = plan.y(b.low)
            let top = min(a, z), bottom = max(a, z)
            if width < 3 {
                stroke(ctx, from: CGPoint(x: x, y: h), to: CGPoint(x: x, y: l), color)
                continue
            }
            if plan.live.style == .bars {
                stroke(ctx, from: CGPoint(x: x, y: h), to: CGPoint(x: x, y: l), color, width: 1.4)
                stroke(ctx, from: CGPoint(x: x - width / 2, y: a), to: CGPoint(x: x, y: a), color, width: 1.4)
                stroke(ctx, from: CGPoint(x: x, y: z), to: CGPoint(x: x + width / 2, y: z), color, width: 1.4)
                continue
            }
            stroke(ctx, from: CGPoint(x: x, y: min(h, l)), to: CGPoint(x: x, y: top), color)
            stroke(ctx, from: CGPoint(x: x, y: bottom), to: CGPoint(x: x, y: max(h, l)), color)
            let body = Path(CGRect(x: x - width / 2, y: top, width: width, height: max(1, bottom - top)))
            if up { ctx.stroke(body, with: .color(color), lineWidth: 1.2) } else { ctx.fill(body, with: .color(color)) }
        }
    }

    /// The closing prices as one line.
    private func drawCloses(_ ctx: GraphicsContext) {
        guard !shown.isEmpty else { return }
        let points = shown.map { CGPoint(x: barX($0), y: plan.y(plan.bars[$0].close)) }
        var path = Path()
        path.addLines(points)
        if plan.live.style == .area, let first = points.first, let last = points.last {
            var under = path
            under.addLine(to: CGPoint(x: last.x, y: plan.frame.plot.height))
            under.addLine(to: CGPoint(x: first.x, y: plan.frame.plot.height))
            under.closeSubpath()
            ctx.fill(under, with: .color(Theme.accent.opacity(0.14)))
        }
        ctx.stroke(path, with: .color(Theme.accent), style: StrokeStyle(lineWidth: 2, lineJoin: .round))
    }

    /// How long the price stayed at each level, with the three levels named.
    private func drawTimeAtPrice(_ ctx: GraphicsContext) {
        guard let t = TimeAtPrice.of(Array(plan.bars[shown])) else { return }
        let widest = min(plan.frame.plot.width * 0.34, 180)
        let row = max(4, min(14, plan.frame.plot.height / CGFloat(max(12, t.levels.count))))
        for level in t.levels {
            let w = CGFloat(level.count) / CGFloat(max(1, t.widest)) * widest
            let strong = level.price == t.most ? 0.6 : level.price >= t.low && level.price <= t.high ? 0.3 : 0.15
            ctx.fill(Path(CGRect(x: 4, y: plan.y(level.price) - row / 2, width: w, height: max(2, row - 1))), with: .color(Theme.accent.opacity(strong)))
        }
        for (price, label, dash) in [(t.high, "Most time, top", [2, 4]), (t.most, "Most time here", []), (t.low, "Most time, bottom", [2, 4])] as [(Double, String, [CGFloat])] {
            let y = plan.y(price)
            stroke(ctx, from: CGPoint(x: 0, y: y), to: CGPoint(x: axisX, y: y), Theme.accent, dash: dash)
            ctx.draw(words("\(label) \(text(price))", Theme.text), at: CGPoint(x: axisX - 4, y: y - 2), anchor: .bottomTrailing)
        }
    }

    /// Another market, starting level with this one at the left edge.
    private func drawCompared(_ ctx: GraphicsContext) {
        guard let line = plan.compared else { return }
        drawSeries(ctx, DrawnLine(compareName, line.values), 4) { plan.y($0) }
    }

    private func drawVolume(_ ctx: GraphicsContext, _ rect: CGRect) {
        var c = ctx
        c.clip(to: Path(rect))
        if plan.live.volumeBox != nil { c.fill(Path(rect), with: .color(Theme.surface.opacity(0.7))) }
        let most = shown.map { plan.bars[$0].volume }.max() ?? 0
        guard most > 0 else { return }
        let width = max(1, CGFloat(plan.view.barWidth) * 0.7), room = max(1, rect.height - 2)
        for i in shown {
            let b = plan.bars[i], up = b.close >= b.open
            let h = CGFloat(b.volume / most) * room
            let bar = Path(CGRect(x: barX(i) - width / 2, y: rect.maxY - h, width: width, height: h))
            if up && width >= 3 { c.stroke(bar, with: .color(Theme.up.opacity(0.7)), lineWidth: 1) } else { c.fill(bar, with: .color((up ? Theme.up : Theme.down).opacity(0.45))) }
        }
        name(ctx, "Volume", rect)
    }

    /// Volume by price, from the left or right edge.
    private func drawProfile(_ ctx: GraphicsContext) {
        guard ["left", "right"].contains(plan.live.volume), plan.live.draws("volume"), !shown.isEmpty else { return }
        let rows = max(12, min(60, Int(plan.frame.plot.height / 7)))
        let amounts = ChartMath.profile(plan.bars[shown], plan.scale, rows: rows, log: plan.live.scale == .log && plan.scale.lowerBound > 0)
        guard let most = amounts.max(), most > 0 else { return }
        let height = plan.frame.plot.height / CGFloat(rows), widest = plan.frame.plot.width * 0.22
        for (i, amount) in amounts.enumerated() where amount > 0 {
            let w = CGFloat(amount / most) * widest
            let x = plan.live.volume == "left" ? 0 : plan.frame.plot.width - w
            let y = plan.live.scale == .inverted ? CGFloat(i) * height : plan.frame.plot.height - CGFloat(i + 1) * height
            ctx.fill(Path(CGRect(x: x, y: y + 0.5, width: w, height: max(1, height - 1))), with: .color(Theme.textMuted.opacity(0.22)))
        }
    }

    // MARK: - studies

    private func drawSeries(_ ctx: GraphicsContext, _ line: DrawnLine, _ look: Int, y: (Double) -> CGFloat) {
        let style = Self.looks[look % Self.looks.count]
        let paint = color(line.ink, style.color)
        let from = max(0, shown.lowerBound - 1), to = min(line.values.count, shown.upperBound + 1)
        guard from < to else { return }
        if line.kind == .bars {
            let zero = y(0), width = max(1, CGFloat(plan.view.barWidth) * 0.6)
            for i in from..<to where line.values[i].isFinite {
                let v = line.values[i], top = min(y(v), zero)
                let bar = Path(CGRect(x: barX(i) - width / 2, y: top, width: width, height: max(1, abs(y(v) - zero))))
                ctx.fill(bar, with: .color(line.ink == nil ? (v >= 0 ? Theme.up : Theme.down).opacity(0.55) : paint))
            }
            return
        }
        if line.kind == .dots {
            for i in from..<to where line.values[i].isFinite {
                ctx.fill(Path(ellipseIn: CGRect(x: barX(i) - 1.5, y: y(line.values[i]) - 1.5, width: 3, height: 3)), with: .color(paint))
            }
            return
        }
        var path = Path(), drawing = false
        for i in from..<to {
            guard line.values[i].isFinite else { drawing = false; continue }
            let p = CGPoint(x: barX(i), y: y(line.values[i]))
            if drawing { path.addLine(to: p) } else { path.move(to: p); drawing = true }
        }
        ctx.stroke(path, with: .color(paint), style: StrokeStyle(lineWidth: 1.4, lineJoin: .round, dash: line.ink == nil ? style.dash : []))
    }

    private func drawOverlays(_ ctx: GraphicsContext) {
        var look = 0
        for study in plan.overlays {
            for line in study.lines {
                drawSeries(ctx, line, look) { plan.y($0) }
                look += 1
            }
            for level in study.levels {
                let y = plan.y(level.price)
                guard y > 0, y < plan.frame.plot.height else { continue }
                stroke(ctx, from: CGPoint(x: 0, y: y), to: CGPoint(x: axisX, y: y), color(level.ink, Theme.textMuted), dash: [2, 4])
                if !level.name.isEmpty { ctx.draw(words(level.name), at: CGPoint(x: axisX - 4, y: y - 2), anchor: .bottomTrailing) }
            }
            drawMarks(ctx, study)
        }
    }

    private func drawMarks(_ ctx: GraphicsContext, _ study: DrawnStudy) {
        for s in study.segments {
            guard let a = plan.x(s.from), let b = plan.x(s.to) else { continue }
            stroke(ctx, from: CGPoint(x: a, y: plan.y(s.fromPrice)), to: CGPoint(x: b, y: plan.y(s.toPrice)), color(s.ink, Theme.text), width: 1.2)
        }
        for m in study.marks {
            guard let at = ChartMath.place(m.time, plan.bars, seconds: plan.seconds) else { continue }
            let i = min(max(Int(at), 0), plan.bars.count - 1)
            guard shown.contains(i) else { continue }
            let y: CGFloat, anchor: UnitPoint
            switch m.place {
            case .above: y = min(plan.y(plan.bars[i].high), plan.y(plan.bars[i].low)) - 3; anchor = .bottom
            case .below: y = max(plan.y(plan.bars[i].high), plan.y(plan.bars[i].low)) + 3; anchor = .top
            case .price: y = plan.y(m.price); anchor = .center
            }
            let label = m.glyph.isEmpty ? m.text : m.text.isEmpty ? m.glyph : "\(m.glyph) \(m.text)"
            ctx.draw(words(label, color(m.ink, Theme.text), bold: true), at: CGPoint(x: barX(i), y: y), anchor: anchor)
        }
    }

    private func drawBands(_ ctx: GraphicsContext) {
        let width = CGFloat(plan.view.barWidth)
        for study in plan.overlays {
            for band in study.bands {
                guard let x = plan.x(band.time), x > -width, x < axisX + width else { continue }
                // Never strong enough to hide the candles, whatever the script asks for.
                ctx.fill(Path(CGRect(x: x - width / 2, y: 0, width: width, height: plan.frame.plot.height)),
                         with: .color(Color(platform: PlatformColor(rgb: band.ink.rgb)).opacity(min(band.ink.alpha, 0.25))))
            }
        }
    }

    private func drawZones(_ ctx: GraphicsContext) {
        for zone in plan.overlays.flatMap(\.zones) {
            guard let a = plan.x(zone.from), let b = plan.x(zone.to) else { continue }
            let rect = CGRect(x: min(a, b), y: min(plan.y(zone.top), plan.y(zone.bottom)), width: max(1, abs(b - a)), height: max(1, abs(plan.y(zone.bottom) - plan.y(zone.top))))
            let base = zone.ink.map { Color(platform: PlatformColor(rgb: $0.rgb)) } ?? Theme.textMuted
            ctx.fill(Path(rect), with: .color(base.opacity(min(zone.ink?.alpha ?? 0.2, 0.3))))
            ctx.stroke(Path(rect), with: .color(base.opacity(0.7)), lineWidth: 1)
            if !zone.text.isEmpty { ctx.draw(words(zone.text, Theme.text), at: CGPoint(x: rect.minX + 4, y: rect.minY + 3), anchor: .topLeading) }
        }
    }

    /// A study with a scale of its own. Its candles stay under the chart's: a
    /// narrow box shows fewer of them, never squeezed ones.
    private func drawLower(_ ctx: GraphicsContext, _ study: DrawnStudy, _ rect: CGRect, boxed: Bool) {
        var c = ctx
        c.clip(to: Path(rect))
        if boxed { c.fill(Path(rect), with: .color(Theme.surface.opacity(0.82))) }
        let left = max(shown.lowerBound, plan.view.index(atX: Double(rect.minX)))
        let right = min(shown.upperBound, plan.view.index(atX: Double(rect.maxX)) + 1)
        let range = study.range(left..<max(left, right))
        let span = range.upperBound - range.lowerBound
        let y: (Double) -> CGFloat = { rect.maxY - CGFloat(($0 - range.lowerBound) / span) * rect.height }
        for level in study.levels where range.contains(level.price) {
            stroke(c, from: CGPoint(x: rect.minX, y: y(level.price)), to: CGPoint(x: rect.maxX, y: y(level.price)), Theme.textMuted.opacity(0.7), width: 0.5, dash: [3, 3])
            if !boxed { ctx.draw(words(Format.volume(level.price)), at: CGPoint(x: rect.maxX + 5, y: y(level.price)), anchor: .leading) }
        }
        for (i, line) in study.lines.enumerated() { drawSeries(c, line, i, y: y) }
        if !boxed { stroke(ctx, from: CGPoint(x: 0, y: rect.minY), to: CGPoint(x: plan.frame.size.width, y: rect.minY), Theme.outline) }
        let digits = study.id == "atr" || study.id == "macd" ? plan.digits : 2
        let reading = study.reading(readAt, digits: digits)
        name(ctx, reading.isEmpty ? study.title : "\(study.title)  \(reading)", rect)
    }

    /// The candle the figures are read at: under the crosshair, or the last.
    private var readAt: Int {
        guard let crosshair else { return plan.bars.count - 1 }
        return min(max(plan.view.index(atX: Double(crosshair.x)), 0), plan.bars.count - 1)
    }

    private func name(_ ctx: GraphicsContext, _ text: String, _ rect: CGRect) {
        ctx.draw(words(text, Theme.text), at: CGPoint(x: rect.minX + 6, y: rect.minY + 4), anchor: .topLeading)
    }

    private func drawLegend(_ ctx: GraphicsContext) {
        let row = plan.font + 5
        var y: CGFloat = 5, look = 0
        if crosshair != nil, plan.bars.indices.contains(readAt) {
            let b = plan.bars[readAt]
            let line = "\(Format.brokerTime(b.time, offsetSeconds: offset))  O \(text(b.open))  H \(text(b.high))  L \(text(b.low))  C \(text(b.close))"
            ctx.draw(words(line, Theme.text, bold: true), at: CGPoint(x: 6, y: y), anchor: .topLeading)
            y += row
        }
        for study in plan.overlays where !study.lines.isEmpty {
            let style = Self.looks[look % Self.looks.count]
            look += study.lines.count
            guard y < plan.frame.plot.height * 0.35 else { continue }
            let mid = y + plan.font / 2 + 1
            stroke(ctx, from: CGPoint(x: 6, y: mid), to: CGPoint(x: 22, y: mid), color(study.lines[0].ink, style.color), width: 2, dash: study.lines[0].ink == nil ? style.dash : [])
            ctx.draw(words("\(study.title)  \(study.reading(readAt, digits: plan.digits))"), at: CGPoint(x: 27, y: y), anchor: .topLeading)
            y += row
        }
        if let line = plan.compared {
            let style = Self.looks[4], mid = y + plan.font / 2 + 1
            stroke(ctx, from: CGPoint(x: 6, y: mid), to: CGPoint(x: 22, y: mid), style.color, width: 2, dash: style.dash)
            let moved = line.percents.indices.contains(readAt) && line.percents[readAt].isFinite ? "  \(Format.signed(line.percents[readAt]))%" : ""
            ctx.draw(words(compareName + moved), at: CGPoint(x: 27, y: y), anchor: .topLeading)
        }
    }

    /// What a script keeps in the corners. Two in one corner go one under the other.
    private func drawTables(_ ctx: GraphicsContext) {
        var taken: [String: CGFloat] = [:]
        for table in plan.tables {
            let row = plan.font + 7, columns = table.rows.first?.count ?? 0
            let widths = (0..<columns).map { c in (table.rows.map { ChartText.width($0[c].text, plan.font) }.max() ?? 0) + 10 }
            let size = CGSize(width: widths.reduce(0, +), height: row * CGFloat(table.rows.count))
            let corner = "\(table.across) \(table.down)", used = taken[corner] ?? 0
            taken[corner] = used + size.height + 4
            let room = plan.frame.plot
            var at = CGPoint(x: table.across < 0 ? 6 : table.across > 0 ? room.width - size.width - 6 : (room.width - size.width) / 2, y: 0)
            // Under the readings on the left.
            at.y = table.down < 0 ? (table.across < 0 ? row * 3 : 6) + used : table.down > 0 ? room.height - size.height - 6 - used : (room.height - size.height) / 2 + used
            ctx.fill(Path(CGRect(origin: at, size: size)), with: .color(Theme.surface.opacity(0.9)))
            for (r, cells) in table.rows.enumerated() {
                var x = at.x
                for (c, cell) in cells.enumerated() {
                    let box = CGRect(x: x, y: at.y + CGFloat(r) * row, width: widths[c], height: row)
                    x += widths[c]
                    if let ink = cell.ink { ctx.fill(Path(box), with: .color(color(ink, Theme.surface))) }
                    // A see-through colour is mostly the card behind it.
                    let ink = cell.ink.flatMap { $0.alpha > 0.6 ? ($0.isDark ? Color.white : Color.black) : nil } ?? Theme.text
                    ctx.draw(words(cell.text, ink), at: CGPoint(x: box.minX + 5, y: box.midY), anchor: .leading)
                }
            }
            ctx.stroke(Path(CGRect(origin: at, size: size)), with: .color(Theme.outline), lineWidth: 1)
        }
    }

    // MARK: - drawings and alerts

    private func inkColor(_ hex: String) -> Color {
        // White on a white chart would not be there at all.
        hex.lowercased() == "#ffffff" ? Theme.text : color(Ink.read(hex), Theme.accent)
    }

    private func drawDrawings(_ ctx: GraphicsContext) {
        for d in plan.drawings { draw(ctx, d, inkColor(d.color)) }
        if let making = plan.making {
            draw(ctx, making, inkColor(ink))
            for p in making.points { dot(ctx, plan.space.at(p)) }
        }
        if let picked = plan.picked { for p in picked.points { dot(ctx, plan.space.at(p)) } }
    }

    private func dot(_ ctx: GraphicsContext, _ p: CGPoint) {
        let shape = Path(CGRect(x: p.x - 5, y: p.y - 5, width: 10, height: 10))
        ctx.fill(shape, with: .color(Theme.surface))
        ctx.stroke(shape, with: .color(Theme.accent), lineWidth: 2)
    }

    private func draw(_ ctx: GraphicsContext, _ d: ChartMarking, _ own: Color) {
        let art = d.art(plan.space, digits: plan.digits, pip: pip), width = CGFloat(min(max(d.width ?? 1.6, 0.5), 8))
        func tone(_ t: DrawingArt.Tone) -> Color { t == .own ? own : t == .gain ? Theme.up : Theme.down }
        for fill in art.fills {
            var path = Path()
            path.addLines(fill.corners)
            path.closeSubpath()
            ctx.fill(path, with: .color(tone(fill.tone).opacity(fill.alpha)))
            if fill.edge { ctx.stroke(path, with: .color(tone(fill.tone)), lineWidth: width) }
        }
        for oval in art.ovals {
            ctx.fill(Path(ellipseIn: oval), with: .color(own.opacity(0.1)))
            ctx.stroke(Path(ellipseIn: oval), with: .color(own), lineWidth: width)
        }
        for line in art.lines { stroke(ctx, from: line.from, to: line.to, own, width: width, dash: line.dashed ? [6, 4] : []) }
        for p in art.dots { ctx.fill(Path(ellipseIn: CGRect(x: p.x - 4, y: p.y - 4, width: 8, height: 8)), with: .color(own)) }
        for word in art.words {
            if word.plate {
                let box = CGRect(x: word.at.x - 3, y: word.at.y - plan.font, width: ChartText.width(word.text, plan.font) + 6, height: plan.font + 5)
                ctx.fill(Path(roundedRect: box, cornerRadius: 3), with: .color(Theme.surface.opacity(0.9)))
            }
            ctx.draw(words(word.text, Theme.text, bold: d.kind == .text), at: CGPoint(x: word.at.x, y: word.at.y + 3), anchor: .bottomLeading)
        }
    }

    private func drawAlerts(_ ctx: GraphicsContext) {
        for alert in alerts {
            guard let price = alert.line else { continue }
            let y = plan.y(price)
            guard y > 4, y < plan.frame.plot.height - 4 else { continue }
            stroke(ctx, from: CGPoint(x: 0, y: y), to: CGPoint(x: axisX, y: y), Theme.accent, dash: [1, 4])
            ctx.draw(words("Alert \(text(price))", Theme.text), at: CGPoint(x: axisX - 4, y: y - 2), anchor: .bottomTrailing)
        }
    }

    /// The chart round a point at twice the size, in the corner away from the finger.
    private func drawLens(_ ctx: GraphicsContext, _ p: CGPoint) {
        let side: CGFloat = 110, left = p.x > plan.frame.plot.width / 2
        let box = CGRect(x: left ? 8 : plan.frame.plot.width - side - 8, y: 8, width: side, height: side)
        var c = ctx
        c.clip(to: Path(ellipseIn: box))
        c.fill(Path(box), with: .color(Theme.background))
        var big = c
        big.translateBy(x: box.midX - p.x * 2, y: box.midY - p.y * 2)
        big.scaleBy(x: 2, y: 2)
        drawCandles(big)
        drawDrawings(big)
        stroke(c, from: CGPoint(x: box.minX, y: box.midY), to: CGPoint(x: box.maxX, y: box.midY), Theme.textMuted)
        stroke(c, from: CGPoint(x: box.midX, y: box.minY), to: CGPoint(x: box.midX, y: box.maxY), Theme.textMuted)
        ctx.stroke(Path(ellipseIn: box), with: .color(Theme.outline), lineWidth: 2)
    }

    // MARK: - prices and trades

    private func tag(_ ctx: GraphicsContext, _ text: String, y: CGFloat, fill: Color, ink: Color) {
        let h = plan.font + 7
        let rect = CGRect(x: axisX + 1, y: y - h / 2, width: ChartFrame.axis - 2, height: h)
        ctx.fill(Path(roundedRect: rect, cornerRadius: 3), with: .color(fill))
        ctx.draw(words(text, ink, bold: true), at: CGPoint(x: rect.minX + 4, y: y), anchor: .leading)
    }

    private func drawQuotes(_ ctx: GraphicsContext) {
        guard let last = plan.bars.last else { return }
        let price = fresh ? (quote?.bid ?? last.close) : last.close
        let y = plan.y(price)
        if plan.live.shows(.quotes), fresh, let quote, quote.ask > 0 {
            let ask = plan.y(quote.ask)
            if ask > 0, ask < plan.frame.plot.height { stroke(ctx, from: CGPoint(x: 0, y: ask), to: CGPoint(x: axisX, y: ask), Theme.textMuted, width: 0.7, dash: [5, 4]) }
            if y > 0, y < plan.frame.plot.height { stroke(ctx, from: CGPoint(x: 0, y: y), to: CGPoint(x: axisX, y: y), Theme.text, width: 0.7, dash: [2, 2]) }
        }
        guard y > 0, y < plan.frame.plot.height else { return }
        tag(ctx, axisText(price), y: y, fill: Theme.surfaceRaised, ink: Theme.text)
        guard plan.live.shows(.countdown), fresh, !plan.live.style.regroups else { return }
        let left = max(0, last.time + plan.seconds - nowMs / 1000)
        let clock = left >= 3600 ? "\(left / 3600)h \(left % 3600 / 60)m" : String(format: "%d:%02d", Int(left / 60), Int(left % 60))
        ctx.draw(words(clock), at: CGPoint(x: axisX + 5, y: y + plan.font + 5), anchor: .leading)
    }

    private func drawLine(_ ctx: GraphicsContext, _ line: PlannedLine) {
        guard line.y >= -4, line.y <= plan.frame.plot.height + 4 else { return }
        stroke(ctx, from: CGPoint(x: 0, y: line.y), to: CGPoint(x: axisX, y: line.y), line.color, width: line.drawing ? 1.6 : 1, dash: line.drawing ? [7, 4] : [])
        let shape = Path(roundedRect: line.tag, cornerRadius: 4)
        ctx.fill(shape, with: .color(Theme.surface))
        ctx.stroke(shape, with: .color(line.color), lineWidth: line.drawing ? 1.5 : 1)
        ctx.draw(words(line.label, Theme.text, bold: line.drawing), at: CGPoint(x: line.tag.minX + 6, y: line.y), anchor: .leading)
        tag(ctx, text(line.price), y: line.y, fill: line.color, ink: Theme.background)
    }

    private func drawHandles(_ ctx: GraphicsContext) {
        guard let place = plan.places.first(where: { $0.id == selected }) else { return }
        let r = place.rect
        ctx.stroke(Path(r), with: .color(Theme.accent), lineWidth: 2)
        for x in [r.minX, r.midX, r.maxX] {
            for y in [r.minY, r.midY, r.maxY] where x != r.midX || y != r.midY {
                let dot = CGRect(x: min(max(x, 5), axisX - 5) - 5, y: min(max(y, 5), plan.frame.plot.height - 5) - 5, width: 10, height: 10)
                ctx.fill(Path(roundedRect: dot, cornerRadius: 2), with: .color(Theme.accent))
            }
        }
    }

    private func drawCrosshair(_ ctx: GraphicsContext) {
        if crosshair == nil, plan.live.shows(.crosshair), let linked, let i = ChartMath.bar(at: linked, plan.bars, seconds: plan.seconds), shown.contains(i) {
            stroke(ctx, from: CGPoint(x: barX(i), y: 0), to: CGPoint(x: barX(i), y: plan.frame.size.height - ChartFrame.foot), Theme.textMuted, dash: [2, 5])
        }
        guard let p = crosshair, p.x < axisX, !plan.bars.isEmpty else { return }
        let x = barX(readAt), foot = plan.frame.size.height - ChartFrame.foot
        stroke(ctx, from: CGPoint(x: x, y: 0), to: CGPoint(x: x, y: foot), Theme.textMuted, dash: [4, 3])
        guard p.y < plan.frame.plot.height else { return }
        stroke(ctx, from: CGPoint(x: 0, y: p.y), to: CGPoint(x: axisX, y: p.y), Theme.textMuted, dash: [4, 3])
        tag(ctx, axisText(plan.price(p.y)), y: p.y, fill: Theme.text, ink: Theme.background)
    }
}
