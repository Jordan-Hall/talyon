import DeskKit
import SwiftUI

/// One chart on the screen: it draws, and it is dragged, stretched and pressed.
struct ChartPane: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @Environment(\.scenePhase) private var phase
    @ObservedObject var feed: ChartFeed
    @ObservedObject private var link = CrosshairLink.shared
    var index: Int

    init(feed: ChartFeed, index: Int) { self.feed = feed; self.index = index }

    @ScaledMetric(relativeTo: .caption2) private var scaled: CGFloat = 11
    /// Where the finger is while a point of a drawing is under it.
    @State private var finger: CGPoint?
    @State private var held: Held?
    @State private var pinch: ChartViewport?

    /// A drag, as it was when the finger came down.
    private struct Held {
        var start: CGPoint
        var at: Date
        var target: ChartTarget
        var view: ChartViewport
        var scale: ClosedRange<Double>
        var box: ChartBox?
        var price: Double
        /// A point of a new drawing is being placed.
        var making = false
        /// The chosen drawing, and which of its points is held; nil holds all of it.
        var drawing: ChartMarking?
        var handle: Int?
        var moved = false
        var crosshair = false
        /// Two fingers took over.
        var over = false
    }

    private var cell: ChartDesk.Cell { desk.cells.indices.contains(index) ? desk.cells[index] : ChartDesk.Cell(market: "XAUUSD", timeframe: "M15") }
    private var symbol: String { model.markets.broker(cell.market) ?? cell.market }
    private var spec: CoreSpec? { model.state?.specs[symbol] }
    private var digits: Int { spec?.digits ?? ChartWords.digits(feed.bars.last?.close ?? 0) }
    /// None while past candles are played back.
    private var quote: CoreTick? { feed.replay == nil ? model.quotes[symbol] : nil }
    /// Large text still leaves room for the candles.
    private var font: CGFloat { min(max(scaled, 10), 15) }
    private var key: ChartFeed.Key {
        ChartFeed.Key(account: model.account?.text ?? "none", symbol: symbol, timeframe: cell.timeframe,
                      ready: phase.showsCharts && (model.connected || (model.client == nil && model.hub?.client != nil)))
    }

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                pointed(TimelineView(.periodic(from: .now, by: 1)) { context in
                    canvas(geo.size, nowMs: Int64(context.date.timeIntervalSince1970 * 1000))
                }
                .contentShape(Rectangle())
                .gesture(drag(geo.size))
                .simultaneousGesture(magnify(geo.size)), geo)
                if feed.shown.isEmpty { empty.frame(width: geo.size.width, height: geo.size.height) }
                buttons(geo.size)
                if let tap = feed.tapped { quickPanel(tap, geo.size) }
            }
            .onAppear { feed.view.plot = ChartFrame(size: geo.size, panes: []).plot }
        }
        .clipped()
        .accessibilityElement(children: .contain)
        .task(id: key) { await run() }
        .task(id: feed.work(desk.live, desk.installed)) { await feed.calculate(desk.live, desk: desk) }
        .task(id: Playing(on: feed.replay?.playing ?? false, speed: feed.replay?.speed ?? .one)) { await play() }
        .onChange(of: model.quotes[symbol]) { _, now in feed.tick(now, desk.live) }
        .onChange(of: desk.live.compare) { _, _ in Task { await feed.compare(model, desk.live) } }
        .onChange(of: router.chartDraft) { _, _ in takeDraft() }
        .onChange(of: desk.magnet, initial: true) { _, now in feed.magnet = now }
        .onChange(of: feed.crosshair) { _, at in
            let on = at.map { $0.x < feed.view.plot.width } ?? false
            link.tell(on ? at.map { space.time($0.x) } : nil, feed, desk)
        }
        .onDisappear { link.tell(nil, feed, desk) }
        .onChange(of: desk.live) { _, live in feed.redraw(live) }
        .onChange(of: model.account?.text) { _, _ in feed.putAway() }
    }

    private struct Playing: Equatable { var on: Bool, speed: ChartReplay.Speed }

    private var space: DrawingSpace { DrawingSpace(view: feed.view, scale: feed.view.scale(feed.shown), bars: feed.shown, seconds: feed.seconds) }

    private func play() async {
        while feed.replay?.playing == true {
            try? await Task.sleep(nanoseconds: UInt64(feed.replay?.speed.wait ?? 450) * 1_000_000)
            if Task.isCancelled { return }
            feed.playBack(desk.live) { replay, _ in replay.step(1) }
        }
    }

    /// An order drawn somewhere else, once this chart is on its market.
    private func takeDraft() {
        guard let draft = router.chartDraft, index == desk.active, feed.key?.symbol == draft.symbol, symbol == draft.symbol else { return }
        router.chartDraft = nil
        guard draft.account == model.account else { feed.note = "The account changed, so the order was not drawn."; return }
        if feed.replay != nil { feed.stopReplay(desk.live) }
        feed.putAway()
        feed.draft = draft
    }

    private func run() async {
        await feed.load(key, model: model, live: desk.live)
        takeDraft()
        while !Task.isCancelled {
            await feed.compare(model, desk.live)
            if desk.live.shows(.alerts) { await desk.readAlerts() }
            try? await Task.sleep(nanoseconds: 20_000_000_000)
            if Task.isCancelled { return }
            await feed.freshen(model, desk.live)
        }
    }

    // MARK: - drawing

    private func planned(_ size: CGSize) -> ChartPlan {
        ChartPlan(size: size, feed: feed, live: desk.live, lines: lines, digits: digits, font: font)
    }

    private func canvas(_ size: CGSize, nowMs: Int64) -> some View {
        let fresh = quote.map { $0.bid > 0 && $0.ask >= $0.bid && TradeMath.fresh(nowMs: nowMs, quoteTimeMs: $0.timeMs, maximumAgeMs: 60_000) } ?? false
        var painter = ChartPainter(plan: planned(size), quote: quote, fresh: fresh && model.connected, nowMs: nowMs,
                                   offset: model.state?.serverUtcOffsetSeconds, selected: feed.selected, crosshair: feed.crosshair)
        painter.ink = desk.ink
        painter.pip = spec?.pipSize ?? pipByName(symbol) ?? 0
        painter.compareName = marketName(desk.live.compare)
        painter.lens = finger
        painter.linked = link.time(for: feed, desk)
        if desk.live.shows(.alerts), feed.replay == nil {
            let market = ChartMarking.market(symbol)
            painter.alerts = desk.alerts.filter { ChartMarking.market($0.symbol) == market || $0.symbol == cell.market }
        }
        return Canvas { ctx, _ in painter.draw(ctx) }
            .background(Theme.background)
            .accessibilityElement()
            .accessibilityLabel("\(marketName(cell.market)) chart, \(ChartWords.timeframe(cell.timeframe))")
            .accessibilityValue(spoken)
            .accessibilityAction(named: "Show the latest") { showLatest() }
            .accessibilityAction(named: "Wider candles") { zoom(1.4) }
            .accessibilityAction(named: "Narrower candles") { zoom(1 / 1.4) }
    }

    private var spoken: String {
        guard let last = feed.shown.last else { return feed.loading ? "Loading" : "No candles" }
        let shown = feed.shown[feed.view.visible(feed.shown.count)]
        let high = shown.map(\.high).max() ?? last.high, low = shown.map(\.low).min() ?? last.low
        return "Now \(Format.price(last.close, digits: digits)). High \(Format.price(high, digits: digits)), low \(Format.price(low, digits: digits)) on screen."
    }

    private func zoom(_ by: Double) { feed.view = feed.view.zoomed(by: by, at: Double(feed.view.plot.width), count: feed.shown.count) }
    private func showLatest() { feed.view.showLatest(feed.shown.count); feed.view.range = nil }

    @ViewBuilder private var empty: some View {
        VStack(spacing: Theme.Space.s) {
            if feed.loading { ProgressView() } else if let problem = feed.problem {
                ProblemLine(problem)
                WideButton("Try again") { Task { await feed.load(key, model: model, live: desk.live) } }
            } else if !feed.bars.isEmpty {
                Text("The price has not moved far enough for \(desk.live.style.label).").textRole(.bodyM).foregroundStyle(Theme.textMuted).multilineTextAlignment(.center)
            } else {
                Text(key.ready ? "No candles for \(marketName(cell.market))." : "Candles show here once an account is connected.")
                    .textRole(.bodyM).foregroundStyle(Theme.textMuted).multilineTextAlignment(.center)
            }
        }
        .padding(Theme.Space.l)
    }

    /// Back to the latest candle, and back to a price scale that follows it.
    @ViewBuilder private func buttons(_ size: CGSize) -> some View {
        let away = !feed.shown.isEmpty && !feed.view.isLatest(feed.shown.count), held = feed.view.range != nil
        if (away || held) && feed.tapped == nil {
            HStack(spacing: Theme.Space.xs) {
                if held { small("Auto scale") { feed.view.range = nil } }
                if away { small("Latest \u{2192}") { feed.view.showLatest(feed.shown.count) } }
            }
            .frame(width: max(0, size.width - ChartFrame.axis - 6), height: max(0, size.height - ChartFrame.foot - 4), alignment: .bottomTrailing)
        }
    }

    private func small(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).textRole(.labelM).foregroundStyle(Theme.text)
                .padding(.horizontal, Theme.Space.s).frame(minHeight: Theme.minTap)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.surfaceRaised))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
        }
        .buttonStyle(.plain)
    }

    // MARK: - lines

    private var trades: [ManagedTrade] {
        guard let state = model.state else { return [] }
        return state.positions.filter { $0.symbol == symbol }.map { ManagedTrade(position: $0) }
            + state.orders.filter { $0.symbol == symbol }.map { ManagedTrade(order: $0) }
    }

    private var lines: [PlannedLine] {
        var out: [PlannedLine] = []
        if let replay = feed.replay {
            guard let trade = replay.trade else { return [] }
            return [PlannedLine(id: "practice:entry", price: trade.entry, label: "\(trade.buy ? "\u{25B2} Practice buy" : "\u{25BC} Practice sell")",
                                color: trade.buy ? Theme.up : Theme.down, drawing: false, movable: false)]
        }
        if desk.live.shows(.trades) { for trade in trades { out += tradeLines(trade) } }
        if let draft = feed.draft, draft.symbol == symbol { out += draftLines(draft) }
        return out
    }

    private func money(_ trade: ManagedTrade, _ entry: Double, _ level: Double) -> String {
        guard let cash = TradeLevels.cashAt(buy: trade.buy, entry: entry, level: level, volume: trade.volume, spec: spec) else { return "" }
        return " " + Format.signed(cash)
    }

    private func tradeLines(_ trade: ManagedTrade) -> [PlannedLine] {
        let change = feed.change.flatMap { $0.trade.id == trade.id ? $0 : nil } ?? TradeLineChange(trade)
        let moving = change.isChanged
        func grip(_ line: OrderLine) -> String { TradeLineChange.canMove(trade, line) ? "\u{2195} " : "" }
        let name = "\(trade.buy ? "\u{25B2}" : "\u{25BC}") \(Format.direction(trade.direction)) \(Format.volume(trade.volume))"
        var out = [PlannedLine(id: "\(trade.id):entry", price: change.entry, label: grip(.entry) + name + (trade.pending ? "" : " \(Format.signed(trade.net))"),
                               color: trade.buy ? Theme.up : Theme.down, drawing: moving && trade.pending, movable: TradeLineChange.canMove(trade, .entry))]
        if change.sl > 0 {
            out.append(PlannedLine(id: "\(trade.id):stop", price: change.sl, label: "\(grip(.stop))Stop\(money(trade, change.entry, change.sl))",
                                   color: Theme.down, drawing: change.sl != trade.sl, movable: true))
        }
        if change.tp > 0 {
            out.append(PlannedLine(id: "\(trade.id):target", price: change.tp, label: "\(grip(.target))Target\(money(trade, change.entry, change.tp))",
                                   color: Theme.up, drawing: change.tp != trade.tp, movable: true))
        }
        return out
    }

    private func draftLines(_ draft: OrderDraft) -> [PlannedLine] {
        func cash(_ line: OrderLine) -> String {
            guard let spec, let value = ChartOrder.money(draft, line, spec) else { return "" }
            return " " + Format.signed(value)
        }
        // A market order fills at the price now, so its entry is not a line to drag.
        var out = [PlannedLine(id: "draft:entry", price: draft.entry, label: "\(draft.isMarket ? "" : "\u{2195} ")\(draft.buy ? "\u{25B2}" : "\u{25BC}") \(ChartOrder.words(draft)) \(Format.volume(draft.lots))",
                               color: draft.buy ? Theme.up : Theme.down, drawing: !draft.isMarket, movable: !draft.isMarket)]
        if draft.sl > 0 { out.append(PlannedLine(id: "draft:stop", price: draft.sl, label: "\u{2195} Stop\(cash(.stop))", color: Theme.down, drawing: true, movable: true)) }
        if draft.tp > 0 { out.append(PlannedLine(id: "draft:target", price: draft.tp, label: "\u{2195} Target\(cash(.target))", color: Theme.up, drawing: true, movable: true)) }
        return out
    }

    // MARK: - touch

    #if os(iOS)
    private static let reach: CGFloat = 22, still = 8.0
    private func pointed(_ chart: some View, _ geo: GeometryProxy) -> some View { landed(chart, geo) }
    #else
    private static let reach: CGFloat = 7, still = 3.0
    /// Wheel, trackpad, hover, right click, arrow keys, and Buy or Sell dropped here.
    private func pointed(_ chart: some View, _ geo: GeometryProxy) -> some View {
        landed(chart, geo).modifier(ChartPointer(
            feed: feed, index: index, dragging: held != nil,
            target: { p in
                let plan = planned(geo.size)
                return chartTarget(at: p, frame: plan.frame, lines: plan.held, places: plan.places, selected: feed.selected, reach: Self.reach)
            },
            plan: { planned(geo.size) },
            reachBack: { await feed.reachBack(model, desk.live) }))
    }
    #endif

    /// Buy or Sell dropped here draws an order at that price.
    private func landed(_ chart: some View, _ geo: GeometryProxy) -> some View {
        chart.modifier(OrderLanding(index: index, frame: geo.frame(in: .global), plan: { planned(geo.size) }, order: { buy, price in startOrder(buy, at: price) }))
    }

    private func magnify(_ size: CGSize) -> some Gesture {
        MagnifyGesture()
            .onChanged { value in
                if pinch == nil {
                    pinch = held?.view ?? feed.view
                    held?.over = true
                    feed.crosshair = nil
                }
                guard let from = pinch else { return }
                feed.view = from.zoomed(by: Double(value.magnification), at: Double(value.startLocation.x), count: feed.shown.count)
            }
            .onEnded { _ in pinch = nil }
    }

    private func drag(_ size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                // A drag the system took away never ended: this is a new one.
                if held == nil || held?.start != value.startLocation { begin(value.startLocation, size) }
                move(value, size)
            }
            .onEnded { value in
                if held?.start != value.startLocation { begin(value.startLocation, size) }
                end(value, size)
            }
    }

    private func begin(_ p: CGPoint, _ size: CGSize) {
        if desk.active != index { desk.active = index }
        let plan = planned(size)
        feed.view.plot = plan.frame.plot
        let target = chartTarget(at: p, frame: plan.frame, lines: plan.held, places: plan.places, selected: feed.selected, reach: Self.reach)
        var box: ChartBox?, price = 0.0
        if case let .box(grab) = target { box = grab.id == "volume" ? (desk.live.volumeBox ?? ChartBox.volume) : desk.live.studyBoxes[grab.id] }
        if case let .line(id) = target { price = plan.lines.first { $0.id == id }?.price ?? 0 }
        var next = Held(start: p, at: Date(), target: target, view: plan.view, scale: plan.scale, box: box, price: price, over: pinch != nil)
        if feed.tool != nil, p.x < plan.frame.plot.width, p.y < plan.frame.plot.height { next.making = true } else if case .plot = target, let picked = plan.picked, !picked.locked {
            next.handle = picked.handle(p, plan.space, reach: Self.reach)
            if next.handle != nil || picked.isHit(p, plan.space, reach: Self.reach / 2) { next.drawing = picked }
        }
        held = next
    }

    private func move(_ value: DragGesture.Value, _ size: CGSize) {
        guard var h = held, !h.over else { return }
        let dx = Double(value.translation.width), dy = Double(value.translation.height)
        if !h.moved {
            // A finger is never quite still.
            guard hypot(dx, dy) > Self.still else { return }
            h.moved = true
            // Pressed first, then moved: read the candles instead of moving them.
            if case .plot = h.target, !h.making, h.drawing == nil, desk.live.shows(.crosshair), Date().timeIntervalSince(h.at) > 0.35 { h.crosshair = true }
            held = h
            feed.tapped = nil
        }
        if h.crosshair { feed.crosshair = value.location; return }
        let space = DrawingSpace(view: h.view, scale: h.scale, bars: feed.shown, seconds: feed.seconds)
        if h.making {
            // Drawn in one go from where the finger came down.
            if feed.tool?.points == 2, feed.points.isEmpty { feed.points = [space.point(h.start, magnet: desk.magnet)] }
            feed.crosshair = value.location
            lens(value.location)
            return
        }
        if let drawing = h.drawing {
            if let i = h.handle {
                let from = space.at(drawing.points[i]), to = CGPoint(x: from.x + dx, y: from.y + dy)
                feed.moving = drawing.moving(point: i, to: space.point(to, magnet: desk.magnet))
                lens(to)
            } else { feed.moving = drawing.moved(byBars: Int((dx / h.view.barWidth).rounded()), dy: CGFloat(dy), space) }
            return
        }
        switch h.target {
        case .plot, .pane:
            feed.view = h.view.panned(dx: dx, dy: dy, count: feed.shown.count)
        case .priceAxis:
            feed.view = h.view.stretchedPrice(dy: dy, from: h.scale)
        case .timeAxis:
            feed.view = h.view.stretchedTime(dx: dx, count: feed.shown.count)
        case let .box(grab):
            guard let box = h.box else { return }
            set(grab.id, box.dragged(grab.grip, dx: dx, dy: dy, plot: h.view.plot))
        case let .line(id):
            moveLine(id, to: h.view.price(h.price, movedBy: dy, h.scale))
        }
    }

    /// A mouse hides nothing, so only a finger needs to see round itself.
    private func lens(_ p: CGPoint) {
        #if os(iOS)
        finger = p
        #endif
    }

    private func end(_ value: DragGesture.Value, _ size: CGSize) {
        defer { held = nil; feed.crosshair = nil; finger = nil; feed.moving = nil }
        guard let h = held, !h.over else { return }
        if h.making {
            let plan = planned(size), p = h.moved ? value.location : h.start
            guard p.x < plan.frame.plot.width, p.y < plan.frame.plot.height else { return }
            feed.press(plan.space.point(p, magnet: desk.magnet), desk)
            return
        }
        if let moved = feed.moving { feed.put(moved, desk); return }
        if h.moved {
            switch h.target {
            case .plot, .pane, .timeAxis: Task { await feed.reachBack(model, desk.live) }
            default: break
            }
            return
        }
        pressed(h, at: value.startLocation, size)
    }

    private func pressed(_ h: Held, at p: CGPoint, _ size: CGSize) {
        if let buy = feed.placing {
            if p.x < h.view.plot.width, p.y < h.view.plot.height { startOrder(buy, at: planned(size).price(p.y)) }
            return
        }
        if feed.tapped != nil { feed.tapped = nil; return }
        if case .plot = h.target, feed.draft == nil, feed.change == nil {
            let plan = planned(size)
            if let hit = ChartMarking.hit(plan.drawings, p, plan.space, reach: max(Self.reach / 2, 6)) {
                feed.selected = nil
                feed.picked = feed.picked == hit.id ? nil : hit.id
                return
            }
        }
        if feed.picked != nil { feed.picked = nil; return }
        switch h.target {
        case let .box(grab): feed.selected = feed.selected == grab.id ? nil : grab.id
        // Scripts share one place, whichever of them was pressed.
        case let .pane(id):
            let id = id.hasPrefix("script:") ? DrawnStudy.scriptBox : id
            feed.selected = feed.selected == id ? nil : id
        case let .line(id): feed.asked = trades.first { id.hasPrefix("\($0.id):") }
        case .plot:
            if feed.selected != nil { feed.selected = nil } else if feed.replay == nil { feed.tapped = p }
        case .priceAxis, .timeAxis: break
        }
    }

    private func set(_ id: String, _ box: ChartBox) {
        desk.change { live in
            if id == "volume" { live.volumeBox = box } else { live.studyBoxes[id] = box }
        }
    }

    private func moveLine(_ id: String, to price: Double) {
        guard price > 0, !feed.sending, let part = id.split(separator: ":").last.flatMap({ OrderLine(rawValue: String($0)) }) else { return }
        if id.hasPrefix("draft:") {
            guard let draft = feed.draft, !(draft.isMarket && part == .entry) else { return }
            feed.draft = ChartOrder.move(draft, part, to: price, bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, digits: digits)
            return
        }
        guard let trade = trades.first(where: { id.hasPrefix("\($0.id):") }) else { return }
        guard feed.draft == nil else { return }
        // One trade at a time, so Apply is never about more than what is on show.
        let current = feed.change.flatMap { $0.trade.id == trade.id ? $0 : nil } ?? TradeLineChange(trade)
        feed.change = current.moved(part, to: price, digits: digits)
    }

    private func startOrder(_ buy: Bool, at price: Double) {
        feed.placing = nil
        feed.tapped = nil
        guard feed.replay == nil else { feed.note = ChartReplay.blocked; return }
        guard !feed.sending else { return }
        feed.tool = nil; feed.points = []; feed.picked = nil; feed.selected = nil
        guard let account = model.account else { feed.note = "Add an account to trade."; return }
        guard let quote, quote.bid > 0 else { feed.note = "Waiting for a live price for \(marketName(cell.market))."; return }
        feed.change = nil
        feed.draft = ChartOrder.new(symbol: symbol, buy: buy, price: price, bid: quote.bid, ask: quote.ask,
                                    lots: ChartLots.read(symbol, spec), digits: digits, account: account)
    }

    // MARK: - the quick panel

    private func quickPanel(_ tap: CGPoint, _ size: CGSize) -> some View {
        let price = ChartOrder.at(planned(size).price(tap.y), digits)
        let panel = CGSize(width: min(230, size.width - 16), height: model.tradingLocked == nil ? 224 : 258)
        let origin = panelOrigin(tap: tap, panel: panel, chart: size)
        return QuickPanel(price: price, digits: digits, market: cell.market, quote: quote, locked: model.tradingLocked,
                          order: { buy in startOrder(buy, at: price) },
                          alert: { feed.tapped = nil; Task { feed.note = await makeAlert(price) } },
                          close: { feed.tapped = nil })
            .frame(width: panel.width)
            .offset(x: origin.x, y: origin.y)
    }

    private func makeAlert(_ price: Double) async -> String {
        guard let hub = model.hub, hub.signedIn, let client = hub.client else { return "Sign in to set price alerts." }
        do {
            _ = try await client.saveMemberAlertJSON(id: nil, payload: try PriceAlert.new(symbol: cell.market, kind: "cross", level: price, everyTime: false, note: ""))
            await desk.readAlerts(now: true)
            return "You are told when \(marketName(cell.market)) crosses \(Format.price(price, digits: digits))."
        } catch { return "The alert was not set. \(model.describe(error))" }
    }
}

/// What can be done at the price that was pressed.
struct QuickPanel: View {
    var price: Double
    var digits: Int
    var market: String
    var quote: CoreTick?
    var locked: String?
    var order: (Bool) -> Void
    var alert: () -> Void
    var close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(Format.price(price, digits: digits)).textRole(.titleM)
                Spacer()
                Button(action: close) { Image(systemName: "xmark").frame(width: Theme.minTap, height: Theme.minTap) }
                    .buttonStyle(.plain).foregroundStyle(Theme.textMuted).accessibilityLabel("Close")
            }
            row(words(true), Theme.up, locked == nil) { order(true) }
            row(words(false), Theme.down, locked == nil) { order(false) }
            if let locked { Text(locked).textRole(.bodyS).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true) }
            row("Alert me at this price", Theme.text, true, alert)
        }
        .padding(.leading, Theme.Space.m)
        .padding(.bottom, Theme.Space.s)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.panel).fill(Theme.surfaceRaised))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.panel).stroke(Theme.outline))
    }

    private func words(_ buy: Bool) -> String {
        let kind = quote.map { ChartOrder.kindAt(buy: buy, price: price, bid: $0.bid, ask: $0.ask) }
        return "\(buy ? "\u{25B2} Buy" : "\u{25BC} Sell")\(kind.map { " \($0)" } ?? "") here"
    }

    private func row(_ title: String, _ color: Color, _ on: Bool, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).textRole(.labelL).foregroundStyle(color)
                .frame(maxWidth: .infinity, minHeight: Theme.minTap + 4, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!on)
        .opacity(on ? 1 : 0.4)
    }
}

enum ChartWords {
    static func timeframe(_ tf: String) -> String {
        switch tf {
        case "M1": return "1 minute"
        case "M5": return "5 minutes"
        case "M15": return "15 minutes"
        case "M30": return "30 minutes"
        case "H1": return "1 hour"
        case "H4": return "4 hours"
        case "W1": return "1 week"
        default: return "1 day"
        }
    }

    /// Decimals for a market the account has no details for yet.
    static func digits(_ price: Double) -> Int { price <= 0 || price >= 20 ? 2 : 5 }
}

/// The size used last for each market.
enum ChartLots {
    static func read(_ symbol: String, _ spec: CoreSpec?) -> Double {
        let kept = UserDefaults.standard.double(forKey: "chartLots:\(symbol)")
        let least = spec?.volumeMin ?? 0.01
        guard kept > 0 else { return least }
        // As it was kept: one this broker does not take is refused when it is used, not moved into its range.
        return kept
    }
    static func keep(_ lots: Double, _ symbol: String) { UserDefaults.standard.set(lots, forKey: "chartLots:\(symbol)") }
}
