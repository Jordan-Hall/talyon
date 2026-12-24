import DeskKit
import SwiftUI

/// The feeds of up to four charts, kept while the app is open.
@MainActor
final class ChartFeeds: ObservableObject {
    let all: [ChartFeed] = (0..<4).map { _ in ChartFeed() }
    /// The sheet a menu asked for.
    @Published var asked: ChartScreen.Sheet?
    /// Asked for from a menu: delete every drawing on the market.
    @Published var clearing = false
}

/// The Chart tab.
struct ChartScreen: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @EnvironmentObject private var hub: HubModel
    @StateObject private var feeds: ChartFeeds
    @State private var sheet: Sheet?
    @State private var room = CGSize.zero
    @State private var whole: CGFloat = 0
    @State private var ladder = false
    /// What was pressed on the chart's sheet: done once the sheet has gone, as
    /// one sheet cannot open from under another.
    @State private var next: (() -> Void)?

    private let alone: Bool

    enum Sheet: String, Identifiable {
        case market, order, studies, layout, compare, views, menu, frames, quick
        var id: String { rawValue }
    }

    /// `feeds` is kept by a window that shows other pages in the same place.
    /// `alone` is an iPhone on its side: only the chart and its price show,
    /// and whatever was being placed or drawn.
    init(feeds: ChartFeeds? = nil, alone: Bool = false) { self.alone = alone; _feeds = StateObject(wrappedValue: feeds ?? ChartFeeds()) }

    private var shown: ChartGrid { desk.grid.fitted(room) }
    private var active: Int { min(desk.active, shown.count - 1) }
    private var feed: ChartFeed { feeds.all[active] }
    private var bar: TradeBarPlace { desk.live.tradeBar ?? .bottom }

    var body: some View {
        VStack(spacing: 0) {
            if !alone { ChartTop(index: active, feed: feed, width: whole, open: { sheet = $0 }) }
            if let problem = desk.problem { ProblemLine(problem).padding(.horizontal, Theme.Space.m) }
            if bar == .top, !alone { ChartActionBar(feed: feed, buySell: true) }
            ProfitBanner(feed: feed)
            HStack(spacing: 1) {
                charts.overlay(alignment: .topLeading) { if alone { ChartAloneLine(feed: feed) } }
                if ladder, whole >= 700 { LadderPanel(feed: feed, close: { ladder = false }).frame(width: 230) }
            }
            .background(GeometryReader { geo in Color.clear.onAppear { whole = geo.size.width }.onChange(of: geo.size.width) { _, now in whole = now } })
            if bar != .top || alone { ChartActionBar(feed: feed, buySell: bar == .bottom && !alone) }
        }
        .background(Theme.background)
        .navigationTitle("Chart")
        .onAppear { fill(); openAsked() }
        .onChange(of: router.chartMarket) { _, _ in openAsked() }
        .onChange(of: feeds.asked, initial: true) { _, asked in
            guard let asked else { return }
            sheet = asked
            feeds.asked = nil
        }
        .task { await desk.load() }
        .clearDrawings($feeds.clearing, feed, desk)
        .sheet(isPresented: Binding(get: { ladder && whole > 0 && whole < 700 }, set: { if !$0 { ladder = false } })) {
            LadderPanel(feed: feed, close: { ladder = false }).environmentObject(model).padding(.top, Theme.Space.m).background(Theme.surface)
                .presentationDetents([.medium, .large]).sheetRoom(width: 320, height: 620)
        }
        .sheet(item: $sheet, onDismiss: { let then = next; next = nil; then?() }) { which in
            // Sheets do not always inherit these.
            sheetBody(which).environmentObject(model).environmentObject(desk).environmentObject(router).environmentObject(hub).tint(Theme.accent).sheetRoom()
        }
    }

    private var charts: some View {
        GeometryReader { geo in
            VStack(spacing: 1) {
                ForEach(Array(starts.enumerated()), id: \.offset) { _, row in
                    HStack(spacing: 1) { ForEach(row, id: \.self) { pane($0) } }
                }
            }
            .background(Theme.outline)
            .onAppear { room = geo.size }
            .onChange(of: geo.size) { _, size in
                // The keyboard or an order bar taking room must not take charts away.
                if size.width != room.width || size.height > room.height { room = size }
            }
        }
        .frame(minHeight: 160)
    }

    /// The chart numbers in each row.
    private var starts: [[Int]] {
        var next = 0
        return shown.rows.map { count -> [Int] in
            defer { next += count }
            return Array(next..<(next + count))
        }
    }

    private func pane(_ i: Int) -> some View {
        VStack(spacing: 0) {
            if shown != .one { PaneHeader(index: i, active: i == active) }
            ChartPane(feed: feeds.all[i], index: i)
                .overlay(alignment: .bottomLeading) { if bar == .chart, i == active { OnChartBar(feed: feeds.all[i]) } }
        }
        .background(Theme.background)
    }

    @ViewBuilder private func sheetBody(_ which: Sheet) -> some View {
        switch which {
        case .market: MarketPicker(index: active)
        case .compare: MarketPicker(index: active, comparing: true)
        case .views: ViewsSheet(index: active)
        case .order: OrderSheet(feed: feed)
        case .studies: StudiesSheet(feed: feed)
        case .frames: TimeframeSheet(index: active)
        case .quick: QuickOrderSheet(symbol: feed.key?.symbol ?? "")
        case .menu:
            ChartMenuSheet(feed: feed, moved: ChartTop.plan(whole, desk.live).moved, ladder: ladder, close: { then in next = then; sheet = nil }, open: { sheet = $0 },
                           flipLadder: { ladder.toggle() }, clear: { feeds.clearing = true })
        case .layout:
            NavigationStack {
                ScrollView { VStack(alignment: .leading, spacing: Theme.Space.l) { ChartLayoutSettings(desk: desk, marked: false) }.padding(Theme.Space.l) }
                    .background(Theme.background)
                    .navigationTitle("Layout")
                    .smallTitle()
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { sheet = nil } } }
            }
        }
    }

    /// Every chart has a market from the start.
    private func fill() {
        let names = model.markets.offer(model.state?.specs.keys.sorted() ?? []).map { model.markets.label($0) }
        let offer = model.brand.symbols.isEmpty ? MarketsView.usual.filter { names.isEmpty || names.contains($0) } + names : model.brand.symbols
        let usual = offer.isEmpty ? MarketsView.usual : offer
        var cells = desk.cells
        while cells.count < 4 { cells.append(ChartDesk.Cell(market: usual[cells.count % usual.count], timeframe: "M15")) }
        if cells != desk.cells { desk.cells = cells }
    }

    private func openAsked() {
        guard let market = router.chartMarket else { return }
        router.chartMarket = nil
        fill()
        // Lists show the broker's own names; the chart keeps the name people read.
        if desk.active != active { desk.active = active }
        desk.cells[active].market = model.markets.label(market)
    }
}

/// The market, its timeframe and its price, on a chart that has the screen to itself.
private struct ChartAloneLine: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var feed: ChartFeed

    var body: some View {
        if let key = feed.key {
            let digits = model.state?.specs[key.symbol]?.digits ?? 2
            let price = model.quotes[key.symbol].map { Format.price($0.bid, digits: digits) } ?? ""
            Text("\(marketName(model.markets.label(key.symbol))) \(key.timeframe) \(price)").textRole(.labelL)
                .padding(.horizontal, Theme.Space.s).padding(.vertical, Theme.Space.xs)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(Theme.surface))
                .padding(Theme.Space.s)
                .allowsHitTesting(false)
        }
    }
}

/// The chart's one toolbar row: the menu, the market with the account in use
/// under it, the timeframe with the candle's time left under it, studies,
/// drawing, a limit or stop order, and More for the rest.
struct ChartTop: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    var index: Int
    @ObservedObject var feed: ChartFeed
    var width: CGFloat
    var open: (ChartScreen.Sheet) -> Void

    #if os(iOS)
    private static let menu = true
    #else
    /// A Mac window has its sidebar.
    private static let menu = false
    #endif

    static func plan(_ width: CGFloat, _ live: LiveChart) -> ChartHeaderPlan {
        ChartHeaderPlan(width: Double(width), menu: menu, wanted: live.shows(.tools) ? [.studies, .draw, .order] : [.studies, .order])
    }

    var body: some View {
        HStack(spacing: 0) {
            if Self.menu { icon("line.3.horizontal", "Menu") { router.openMenu() } }
            if desk.cells.indices.contains(index) {
                market(marketName(desk.cells[index].market))
                // The timeframe keeps its width; a long market name gives way.
                TimeframeMenu(index: index, feed: feed) { open(.frames) }.layoutPriority(1)
            }
            Spacer(minLength: 0)
            ForEach(Self.plan(width, desk.live).shown, id: \.self) { which in
                switch which {
                case .studies: icon("waveform.path.ecg", "Studies and scripts") { open(.studies) }
                case .draw: DrawMenu(feed: feed)
                case .order: orderIcon
                }
            }
            icon("ellipsis.circle", "More for this chart") { open(.menu) }
        }
        .padding(.horizontal, CGFloat(ChartHeaderPlan.edge))
        .frame(minHeight: Theme.minTap)
    }

    private func market(_ name: String) -> some View {
        let armed = model.state?.engine.armed == true, up = model.connected || model.connecting
        return Button { open(.market) } label: {
            VStack(alignment: .leading, spacing: 0) {
                Text("\(name) \u{25BE}").textRole(.titleS).foregroundStyle(Theme.text)
                Text(AccountCaption.short(name: model.accountName, any: model.hasAccount, paper: model.onPaper, connected: up, armed: armed))
                    .textRole(.labelS).foregroundStyle(Theme.textMuted)
            }
            .lineLimit(1).truncationMode(.tail)
            .padding(.leading, Theme.Space.xs)
            .frame(minHeight: Theme.minTap).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Market, \(name). \(AccountCaption.spoken(name: model.accountName, any: model.hasAccount, paper: model.onPaper, connected: up, armed: armed))")
        .accessibilityHint("Chooses a market, or switches account")
    }

    private var orderIcon: some View {
        Button { ChartTop.newOrder(feed) { open(.order) } } label: {
            PendingOrderMark().frame(width: 24, height: 24).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel("Limit or stop order").help("Limit or stop order")
    }

    /// Nothing is ordered while old candles are being played.
    static func newOrder(_ feed: ChartFeed, _ go: () -> Void) {
        if feed.replay == nil { go() } else { feed.note = ChartReplay.blocked }
    }

    private func icon(_ name: String, _ words: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: name).font(.system(size: 19)).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle()) }
            .buttonStyle(.plain).foregroundStyle(Theme.textMuted).accessibilityLabel(words).help(words)
    }
}

/// An order that waits for its price: the price now, dashed, with an order below it and one above.
private struct PendingOrderMark: View {
    var body: some View {
        Canvas { ctx, size in
            let u = size.width / 24
            ctx.stroke(Path { $0.move(to: CGPoint(x: 2 * u, y: 12 * u)); $0.addLine(to: CGPoint(x: 22 * u, y: 12 * u)) },
                       with: .color(Theme.textMuted), style: StrokeStyle(lineWidth: 1.8 * u, dash: [3 * u, 2.4 * u]))
            func triangle(_ x: CGFloat, tip: CGFloat, base: CGFloat, _ color: Color) {
                ctx.fill(Path { p in
                    p.move(to: CGPoint(x: x * u, y: tip * u))
                    p.addLine(to: CGPoint(x: (x - 4.5) * u, y: base * u))
                    p.addLine(to: CGPoint(x: (x + 4.5) * u, y: base * u))
                    p.closeSubpath()
                }, with: .color(color))
            }
            triangle(7.5, tip: 15, base: 21.5, Theme.up)
            triangle(16.5, tip: 9, base: 2.5, Theme.down)
        }
    }
}

extension View {
    /// The one question before 1-click is turned on.
    func askOneClick(_ asking: Binding<Bool>) -> some View { modifier(AskOneClick(asking: asking)) }
}

private struct AskOneClick: ViewModifier {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @Binding var asking: Bool
    /// The account it was asked for, whatever is in use when it is answered.
    @State private var account: AccountKey?

    func body(content: Content) -> some View {
        content
            .onChange(of: asking) { _, now in if now { account = model.account } }
            .confirmationDialog(OneClickWords.title, isPresented: $asking, titleVisibility: .visible) {
                Button(OneClickWords.yes) { if account == model.account { desk.setOneClick(true, account) } }
                Button(OneClickWords.no, role: .cancel) {}
            } message: {
                // The rule for whichever market is on the chart now; the others are checked when an order is sent.
                Text(OneClickWords.body(account: model.accountName, stopRule: desk.cells.first.flatMap { model.stopRule(model.markets.broker($0.market) ?? $0.market) }))
            }
    }
}

/// Everything the More button holds, short enough to see at once: what the
/// chart shows, then what you trade with, then one row for each other group,
/// which opens in the same sheet with a way back.
struct ChartMenuSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @ObservedObject var feed: ChartFeed
    /// The toolbar icons that did not fit.
    var moved: [ChartHeaderIcon]
    var ladder: Bool
    /// Closes the sheet, then does this.
    var close: ((() -> Void)?) -> Void
    var open: (ChartScreen.Sheet) -> Void
    var flipLadder: () -> Void
    var clear: () -> Void
    @State private var asking = false

    init(feed: ChartFeed, moved: [ChartHeaderIcon], ladder: Bool, close: @escaping ((() -> Void)?) -> Void, open: @escaping (ChartScreen.Sheet) -> Void,
         flipLadder: @escaping () -> Void, clear: @escaping () -> Void) {
        self.feed = feed; self.moved = moved; self.ladder = ladder; self.close = close; self.open = open; self.flipLadder = flipLadder; self.clear = clear
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    if !moved.isEmpty {
                        Heading("On this chart")
                        grid {
                            if moved.contains(.studies) { tile("Studies and scripts", "waveform.path.ecg") { open(.studies) } }
                            if moved.contains(.draw) { drawing }
                            if moved.contains(.order) { tile("Limit or stop order", "plus") { ChartTop.newOrder(feed) { open(.order) } } }
                        }
                    }
                    Heading("Show on the chart")
                    Wrap(spacing: Theme.Space.s) {
                        FilterChip(title: "Buy and Sell", selected: desk.live.tradeBar != .hidden) { desk.flipBar() }
                        ForEach([ChartShown.trades, .quotes, .crosshair], id: \.self) { what in
                            FilterChip(title: what.label, selected: desk.live.shows(what)) { desk.flip(what) }
                        }
                        FilterChip(title: "Volume", selected: desk.live.volumeShown) { desk.change { $0.flipVolume() } }
                        FilterChip(title: "Magnet", selected: desk.magnet != .off) { desk.magnet = desk.magnet == .off ? .weak : .off }
                    }
                    Heading("Trade").padding(.top, Theme.Space.xs)
                    grid {
                        oneClick
                        tile("Size, stop and target", "slider.horizontal.3") { open(.quick) }
                        tile("Your trades", "list.bullet.rectangle") { router.open(.trades) }
                        tile(ladder ? "Close the price ladder" : "Price ladder", "list.number", flipLadder)
                    }
                    VStack(spacing: 0) {
                        more("Look", "Style, scale, layout and saved views") { look }
                        more("Tools", "Bar replay, studies and drawing") { tools }
                        more("Go to", "Markets, price alerts, calendar") { places }
                    }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(Theme.background)
            .navigationTitle("This chart")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { close(nil) } } }
        }
        .askOneClick($asking)
        .presentationDetents([.medium, .large])
    }

    /// Changes in place: the menu stays open.
    private var oneClick: some View {
        let account = model.account, on = desk.oneClick(account)
        return Button { if on { desk.setOneClick(false, account) } else { asking = true } } label: { TileFace(title: on ? "1-click: on" : "1-click: off", icon: on ? "bolt.fill" : "bolt") }
            .buttonStyle(.plain)
            .disabled(account == nil)
            .accessibilityHint(on ? "Every order asks first again" : "Orders are sent at once, without asking")
    }

    private var drawing: some View {
        choice("Draw", "pencil.tip") { DrawItems(feed: feed, desk: desk, clear: { close(clear) }, picked: { close(nil) }) }
    }

    // MARK: the groups that open

    @ViewBuilder private var look: some View {
        tile("Chart settings", "gearshape") { router.open(.chartSettings) }
        choice("Style: \(style.label)", "chart.bar.xaxis") {
            Picker("Chart style", selection: Binding(get: { style }, set: { to in desk.change { $0.style = to } })) {
                ForEach(ChartStyle.offered, id: \.self) { Text($0.label).tag($0) }
            }
        }
        choice("Scale: \(desk.live.scale.label)", "arrow.up.and.down") {
            Picker("Price scale", selection: Binding(get: { desk.live.scale }, set: { to in desk.change { $0.scale = to } })) {
                ForEach(ScaleMode.allCases, id: \.self) { Text($0.label).tag($0) }
            }
        }
        tile("Layout", "rectangle.split.2x2") { open(.layout) }
        tile("Saved views", "bookmark") { open(.views) }
        tile(desk.live.compare.isEmpty ? "Compare with a market" : "Compared with \(marketName(desk.live.compare))", "arrow.triangle.branch") { open(.compare) }
    }

    @ViewBuilder private var tools: some View {
        tile(feed.replay == nil ? "Bar replay" : "Stop bar replay", "play") { if feed.replay == nil { feed.startReplay(desk.live) } else { feed.stopReplay(desk.live) } }
            .disabled(feed.bars.isEmpty)
        tile("Studies and scripts", "waveform.path.ecg") { open(.studies) }
        drawing
        tile("Pine Studio", "chevron.left.forwardslash.chevron.right") { router.open(.pine) }
        if hub.viewer.features.contains("orderflow") { tile("Order flow", "square.grid.3x3") { router.open(.orderFlow) } }
        tile("Ask AI", "text.bubble") { router.open(.ai) }
    }

    @ViewBuilder private var places: some View {
        tile("Markets", "list.dash") { router.open(.markets) }
        tile("Price alerts", "bell") { router.open(.alerts) }
        tile("Calendar and news", "calendar") { router.open(.calendar) }
        tile("Strategies", "bolt") { router.open(.strategies) }
        tile("Marketplace", "bag") { router.open(.marketplace) }
        tile("Accounts", "person.crop.circle") { router.open(.accounts) }
    }

    private var style: ChartStyle { desk.live.style == .hollow ? .candles : desk.live.style }

    // MARK: pieces

    private func more<Tiles: View>(_ title: String, _ line: String, @ViewBuilder _ tiles: @escaping () -> Tiles) -> some View {
        VStack(spacing: 0) {
            Divider()
            NavigationLink {
                ScrollView { grid(tiles).padding(Theme.Space.l) }
                    .background(Theme.background)
                    .navigationTitle(title)
                    .smallTitle()
            } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(title).textRole(.titleS).foregroundStyle(Theme.text)
                        Text(line).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                }
                .frame(minHeight: Theme.minTap + 8).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private func grid<Tiles: View>(@ViewBuilder _ tiles: () -> Tiles) -> some View {
        LazyVGrid(columns: [GridItem(.flexible(), spacing: Theme.Space.s), GridItem(.flexible())], spacing: Theme.Space.s) { tiles() }
    }

    private func tile(_ title: String, _ icon: String, _ action: @escaping () -> Void) -> some View {
        Button { close(action) } label: { TileFace(title: title, icon: icon) }.buttonStyle(.plain)
    }

    private func choice<Items: View>(_ title: String, _ icon: String, @ViewBuilder _ items: () -> Items) -> some View {
        Menu { items() } label: { TileFace(title: title + " \u{25BE}", icon: icon) }.buttonStyle(.plain)
    }
}

private struct TileFace: View {
    var title: String
    var icon: String
    var body: some View {
        HStack(spacing: Theme.Space.s) {
            Image(systemName: icon).foregroundStyle(Theme.accent).frame(width: 22).accessibilityHidden(true)
            Text(title).textRole(.labelL).foregroundStyle(Theme.text).lineLimit(2).multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.vertical, Theme.Space.xs)
        .frame(maxWidth: .infinity, minHeight: Theme.minTap + 4, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
        .contentShape(Rectangle())
    }
}

/// The timeframe, with the time left on its candle under it: the member's
/// favourites, then every other one.
struct TimeframeMenu: View {
    @EnvironmentObject private var desk: ChartDesk
    var index: Int
    @ObservedObject var feed: ChartFeed
    var all: () -> Void

    init(index: Int, feed: ChartFeed, all: @escaping () -> Void) { self.index = index; self.feed = feed; self.all = all }

    var body: some View {
        let now = desk.cells.indices.contains(index) ? desk.cells[index].timeframe : "M15"
        let kept = FavouriteFrames.shown(desk.live.frames, offered: ChartDesk.timeframes)
        Menu {
            Picker("Timeframe", selection: Binding(get: { now }, set: { if desk.cells.indices.contains(index) { desk.cells[index].timeframe = $0 } })) {
                ForEach(kept.contains(now) ? kept : [now] + kept, id: \.self) { Text(ChartWords.timeframe($0)).tag($0) }
            }
            Button("All timeframes and favourites\u{2026}", action: all)
        } label: {
            Text("\(now) \u{25BE}").textRole(.titleS).foregroundStyle(Theme.text)
                .padding(.bottom, counts ? 13 : 0)
                .frame(minWidth: CGFloat(ChartHeaderPlan.timeframe), minHeight: Theme.minTap).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .fixedSize()
        .accessibilityLabel("Timeframe, \(ChartWords.timeframe(now))")
        // Outside the menu's own label, so a tick never disturbs an open menu.
        .overlay(alignment: .bottom) { if counts { clock.padding(.bottom, 4).allowsHitTesting(false) } }
    }

    private var counts: Bool { feed.replay == nil && feed.bars.last != nil }

    private var clock: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let left = feed.bars.last.flatMap { CandleClock.left(open: $0.time, seconds: feed.seconds, nowMs: Int64(context.date.timeIntervalSince1970 * 1000)) }
            Text(left.map(CandleClock.words) ?? "").textRole(.labelS).monospacedDigit().foregroundStyle(Theme.textMuted).lineLimit(1)
                .accessibilityLabel(left.map { "Candle closes in \(CandleClock.words($0))" } ?? "")
        }
    }
}

/// Every timeframe, and which ones are kept at the top in which order.
struct TimeframeSheet: View {
    @EnvironmentObject private var desk: ChartDesk
    @Environment(\.dismiss) private var dismiss
    var index: Int

    init(index: Int) { self.index = index }

    var body: some View {
        let kept = FavouriteFrames.shown(desk.live.frames, offered: ChartDesk.timeframes)
        let now = desk.cells.indices.contains(index) ? desk.cells[index].timeframe : ""
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    Card("Favourites", note: "These are in the timeframe\u{2019}s short list, in this order.") {
                        if kept.isEmpty { Text("None. Press a star below to add one.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                        ForEach(Array(kept.enumerated()), id: \.element) { i, frame in
                            HStack(spacing: Theme.Space.s) {
                                Text("\u{2605} \(ChartWords.timeframe(frame))").textRole(.bodyL)
                                Spacer(minLength: 0)
                                step("chevron.up", "Move \(ChartWords.timeframe(frame)) earlier", i > 0) { move(frame, -1) }
                                step("chevron.down", "Move \(ChartWords.timeframe(frame)) later", i < kept.count - 1) { move(frame, 1) }
                            }
                        }
                    }
                    Card("All timeframes") {
                        ForEach(ChartDesk.timeframes, id: \.self) { frame in
                            HStack(spacing: Theme.Space.s) {
                                Button {
                                    if desk.cells.indices.contains(index) { desk.cells[index].timeframe = frame }
                                    dismiss()
                                } label: {
                                    Text("\(frame == now ? "\u{2713} " : "")\(ChartWords.timeframe(frame))").textRole(.bodyL).foregroundStyle(Theme.text)
                                        .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading).contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .accessibilityAddTraits(frame == now ? .isSelected : [])
                                step(kept.contains(frame) ? "star.fill" : "star", kept.contains(frame) ? "Remove \(ChartWords.timeframe(frame)) from favourites" : "Add \(ChartWords.timeframe(frame)) to favourites", true) {
                                    desk.change { $0.favourites = FavouriteFrames.toggled($0.frames, frame) }
                                }
                            }
                        }
                    }
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle("Timeframe")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }

    private func move(_ frame: String, _ by: Int) {
        desk.change { $0.favourites = FavouriteFrames.moved($0.frames, frame, by: by, offered: ChartDesk.timeframes) }
    }

    private func step(_ icon: String, _ words: String, _ on: Bool, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: icon).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle()) }
            .buttonStyle(.plain).foregroundStyle(on ? Theme.accent : Theme.textMuted.opacity(0.4)).disabled(!on).accessibilityLabel(words).help(words)
    }
}

/// Over each chart when there is more than one.
struct PaneHeader: View {
    @EnvironmentObject private var desk: ChartDesk
    var index: Int
    var active: Bool

    var body: some View {
        if desk.cells.indices.contains(index) {
            let cell = desk.cells[index]
            HStack(spacing: Theme.Space.xs) {
                Button { desk.active = index } label: {
                    Text("\(active ? "\u{25CF} " : "")\(marketName(cell.market)) \(cell.timeframe)").textRole(.labelL)
                        .foregroundStyle(active ? Theme.text : Theme.textMuted).lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(active ? .isSelected : [])
                .accessibilityHint("Chooses this chart for the buttons above")
                if index > 0 {
                    Button("Make main") {
                        desk.cells.swapAt(0, index)
                        desk.active = 0
                    }
                    .textRole(.labelM).frame(minHeight: Theme.minTap)
                }
            }
            .padding(.horizontal, Theme.Space.s)
        }
    }
}

struct MarketPicker: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    var index: Int
    /// Chooses the market laid over the chart, instead of the chart's own.
    var comparing = false
    @State private var query = ""

    init(index: Int, comparing: Bool = false) { self.index = index; self.comparing = comparing }

    private var now: String { comparing ? desk.live.compare : desk.cells.indices.contains(index) ? desk.cells[index].market : "" }
    private func choose(_ name: String) {
        if comparing { desk.change { $0.compare = name } } else if desk.cells.indices.contains(index) { desk.cells[index].market = name }
        dismiss()
    }

    var body: some View {
        let known = model.markets.offer(model.state?.specs.keys.sorted() ?? []).map { model.markets.label($0) }
        let all = known.isEmpty ? MarketsView.usual : known
        let asked = query.trimmingCharacters(in: .whitespaces).lowercased()
        let hits = all.filter { asked.isEmpty || $0.lowercased().contains(asked) || marketName($0).lowercased().contains(asked) || MarketsView.description(of: $0).lowercased().contains(asked) }
        NavigationStack {
            List {
                if !comparing, asked.isEmpty {
                    Button { dismiss(); router.open(.accounts) } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(model.accountName).textRole(.bodyL).foregroundStyle(Theme.text)
                                Text(AccountCaption.spoken(name: model.accountName, any: model.hasAccount, paper: model.onPaper, connected: model.connected || model.connecting,
                                                        armed: model.state?.engine.armed == true) + ". Switch account").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                }
                if hits.isEmpty { Text("No market called \u{201C}\(query)\u{201D} on this account.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                if comparing, !desk.live.compare.isEmpty { Button("Take \(marketName(desk.live.compare)) off the chart") { choose("") }.frame(minHeight: Theme.minTap) }
                ForEach(hits.prefix(200), id: \.self) { name in
                    let on = now == name
                    Button { choose(name) } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(name).textRole(.bodyL).foregroundStyle(Theme.text)
                                Text(MarketsView.description(of: name)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer()
                            if on { Image(systemName: "checkmark").accessibilityHidden(true) }
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .findField($query, prompt: "Search markets")
            .navigationTitle(comparing ? "Compare with" : "Market")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}

/// A limit or stop order: buy or sell, then the price is pressed on the chart.
struct OrderSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var feed: ChartFeed

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    if let locked = model.tradingLocked {
                        ProblemLine(locked)
                        WideButton("Accounts", .main) { dismiss(); router.open(.accounts) }
                    } else {
                        choice(true, "Press below the price now to buy lower than now (a limit), or above it to buy if it breaks up (a stop).")
                        choice(false, "Press above the price now to sell higher than now (a limit), or below it to sell if it breaks down (a stop).")
                        Card("At the price now", note: "Draws the order first, so you can add a stop or target before it is sent.") {
                            HStack(spacing: Theme.Space.s) {
                                WideButton("\u{25B2} Plan a buy") { plan(true) }
                                WideButton("\u{25BC} Plan a sell") { plan(false) }
                            }
                            .disabled(quote == nil || spec == nil)
                        }
                        Text("You can drag the line, change the size and add a stop or target before it is sent.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    }
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle("New order")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }

    private var symbol: String { feed.key?.symbol ?? "" }
    private var spec: CoreSpec? { model.state?.specs[symbol] }
    private var quote: CoreTick? { model.quotes[symbol].flatMap { $0.bid > 0 && $0.ask > 0 ? $0 : nil } }

    private func plan(_ buy: Bool) {
        guard let quote, let account = model.account else { return }
        feed.putAway()
        feed.draft = OrderDraft(symbol: symbol, buy: buy, kind: "market", entry: buy ? quote.ask : quote.bid, lots: ChartLots.read(symbol, spec), account: account)
        dismiss()
    }

    private func choice(_ buy: Bool, _ about: String) -> some View {
        Card {
            WideButton(buy ? "\u{25B2} Buy at a price" : "\u{25BC} Sell at a price", .main) {
                feed.putAway()
                feed.placing = buy
                dismiss()
            }
            Text(about).textRole(.bodyM).foregroundStyle(Theme.textMuted)
        }
    }
}

/// The Layout sheet, and the Chart settings page: one set of controls.
struct ChartLayoutSettings: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var desk: ChartDesk
    /// On the settings page each part is marked for the search.
    var marked: Bool
    @State private var asking = false

    var body: some View {
        part("chart.bar") {
            Card("Buy and Sell bar") {
                ChoiceList(options: TradeBarPlace.allCases.map { (value: $0, label: $0.label) },
                           selection: Binding(get: { desk.live.tradeBar ?? .bottom }, set: { place in desk.change { $0.tradeBar = place } }))
            }
        }
        part("chart.oneclick") { oneClick }
        part("chart.count") {
            Card("Charts on screen", note: "When they do not all fit, the most that do are shown.") {
                ChoiceList(options: ChartGrid.allCases.map { (value: $0, label: $0.label) }, selection: $desk.grid)
            }
        }
        part("chart.show") {
            Card("Show on the chart") {
                ForEach(ChartShown.here, id: \.self) { what in
                    SwitchRow(what.label, isOn: Binding(get: { desk.live.shows(what) }, set: { on in if on != desk.live.shows(what) { desk.flip(what) } }))
                }
            }
        }
        part("chart.standard") {
            Card("Back to standard", note: "Puts every place and switch back. Your studies and scripts stay.") {
                WideButton("Back to standard") { desk.grid = .one; desk.change { $0.backToStandard() } }
            }
        }
    }

    private var oneClick: some View {
        let account = model.account, on = desk.oneClick(account)
        return Card("1-click trading") {
            SwitchRow("Send without asking", note: on ? OneClickWords.on : OneClickWords.off, isOn: Binding(get: { on }, set: { want in
                if want { asking = true } else { desk.setOneClick(false, account) }
            }))
            .disabled(account == nil)
            Text(account == nil ? "Add an account first." : "For \(model.accountName) only.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        .askOneClick($asking)
    }

    @ViewBuilder private func part<Content: View>(_ id: String, @ViewBuilder _ content: () -> Content) -> some View {
        if marked { content().setting(id) } else { content() }
    }
}
