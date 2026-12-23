import DeskKit
import SwiftUI

/// The order-flow page: what waits in the exchanges' books and what trades,
/// lined up with your own chart. The same views as the website.
struct OrderFlowView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @Environment(\.scenePhase) private var phase
    @StateObject private var feed = OrderFlowFeed()
    @State private var offer: FlowOffer?
    @State private var sym = "BTCUSD"
    @State private var settings = FlowSettings()
    @State private var tab = Tab.footprint
    @State private var window = FlowWindow()
    @State private var asks = 0
    @State private var asking = false
    @State private var problem: String?
    @State private var wide = false
    @State private var note: String?
    /// The chart's price when no account has this market.
    @State private var close: (price: Double, at: Double)?

    enum Tab: String, CaseIterable {
        case ladder = "Ladder", footprint = "Footprint", profile = "Profile", tape = "Smart tape", replay = "Replay", settings = "Settings"
    }

    private var key: String { "gd.orderflow.settings." + hub.email }
    private var broker: String? { FlowLadder.market(sym, Array(model.state?.specs.keys.sorted() ?? [])) }
    private var quote: CoreTick? { broker.flatMap { model.quotes[$0] } }
    private var meta: FlowMeta? { feed.store.meta ?? feed.live.meta }
    private var decimals: Int {
        if let broker, let digits = model.state?.specs[broker]?.digits { return digits }
        guard let meta else { return 2 }
        return (feed.offset ?? 0) != 0 ? 2 : FlowWords.decimals(tick: feed.store.book?.tick ?? 100, pd: meta.pd)
    }
    private var joining: Joining {
        Joining(key: OrderFlowFeed.Key(member: hub.email, sym: sym, venues: settings.venues, ask: asks), on: phase.showsCharts && hub.signedIn && offer != nil)
    }
    private struct Joining: Equatable { var key: OrderFlowFeed.Key, on: Bool }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.m) {
                head
                if let problem { ProblemLine(problem) }
                if let offer, offer.goldOffered, !offer.goldAnswered, feed.refused != .certify {
                    if asking { FlowQuestionsForm { asking = false; Task { await readOffer() } } }
                    else { WideButton("Turn on gold order flow: answer a few questions") { asking = true } }
                }
                if let why = feed.refused {
                    if why == .certify { FlowQuestionsForm { asks += 1 } } else { ProblemLine(why.words) }
                } else if let meta { flow(meta) } else {
                    Text(feed.line).textRole(.bodyM)
                    Text("The heat, ladder and tape appear here once the first order flow arrives.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                }
            }
            .padding(Theme.Space.m)
        }
        .background(Theme.background)
        .background(GeometryReader { geo in Color.clear.onAppear { wide = geo.size.width >= 860 }.onChange(of: geo.size.width) { _, now in wide = now >= 860 } })
        .navigationTitle("Order flow")
        .task(id: hub.email) { settings = FlowSettings.read(UserDefaults.standard.data(forKey: key)); await readOffer() }
        .onChange(of: settings) { _, now in UserDefaults.standard.set(try? JSONEncoder().encode(now), forKey: key) }
        .task(id: joining) { if joining.on, let client = hub.client { await feed.run(client, joining.key) } }
        .task { await feed.beat { chartPrice } }
        .task(id: "\(sym)|\(broker ?? "")|\(phase.showsCharts)") { await watch() }
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            HStack {
                Picker("Market", selection: Binding(get: { sym }, set: { sym = $0; window = FlowWindow(); note = nil; close = nil })) {
                    ForEach(Array(Set((offer?.markets ?? []) + [sym])).sorted(), id: \.self) { Text(marketName($0)).tag($0) }
                }
                .fixedSize()
                Spacer(minLength: 0)
                if let meta { Text(meta.source).textRole(.labelM).foregroundStyle(Theme.textMuted) }
            }
            if let meta, feed.refused == nil {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.m) {
                        if !feed.live.caughtUp { Text("\u{21BB} Loading the last hour\u{2026}").textRole(.labelM) }
                        ForEach(settings.venues, id: \.self) { id in
                            let state = feed.live.status[id] ?? .empty
                            Text("\(state.shape) \(venue(id, meta)) \(state.words)").textRole(.labelM).foregroundStyle(state == .live ? Theme.text : Theme.textMuted)
                        }
                    }
                }
                Text(FlowWords.aligned(meta.source, feed.offset, decimals: meta.pd)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                if !feed.line.isEmpty { Text(feed.line).textRole(.bodyM) }
            }
            if feed.replay != nil { ProblemLine("Replay: showing the past. Live order flow carries on underneath.") }
        }
    }

    private func venue(_ id: Int, _ meta: FlowMeta) -> String { meta.venues.first { $0.id == id }?.label ?? "Exchange \(id + 1)" }

    @ViewBuilder private func flow(_ meta: FlowMeta) -> some View {
        let tabs = Tab.allCases.filter { $0 != .ladder || !wide }
        HStack(alignment: .top, spacing: Theme.Space.m) {
            VStack(alignment: .leading, spacing: Theme.Space.s) {
                FlowHeatChart(drawing: drawing(meta), window: $window, note: $note, now: newest, building: tab == .profile ? profile(meta).building : [])
                    .frame(height: 420)
                if let note { Text(note).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                HStack {
                    Text("Brighter is more waiting at that price.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    Spacer(minLength: 0)
                    Button("\u{2212}") { window.zoom(1 / 1.5, from: window) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap).accessibilityLabel("Show more time")
                    Button("+") { window.zoom(1.5, from: window) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap).accessibilityLabel("Show less time")
                    if window.end != nil || window.middle != nil { Button("Back to now") { window.end = nil; window.middle = nil }.frame(minHeight: Theme.minTap) }
                }
            }
            if wide { ladder(meta).frame(width: 380) }
        }
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Theme.Space.s) {
                ForEach(tabs, id: \.self) { t in FilterChip(title: t == .replay && feed.replay != nil ? "Replay (on)" : t.rawValue, selected: tab == t) { tab = t } }
            }
        }
        switch tab {
        case .ladder: if wide { Color.clear.frame(height: 1).onAppear { tab = .footprint } } else { ladder(meta) }
        case .footprint: footprint(meta)
        case .profile: profileCard(meta)
        case .tape: tape(meta)
        case .replay: FlowReplayCard(feed: feed, sym: sym, venues: settings.venues, res: settings.heatRes, meta: meta)
        case .settings: FlowSettingsCard(settings: $settings, meta: meta)
        }
    }

    private var newest: Int64 { feed.replay?.at ?? max(feed.live.newest, Int64(OrderFlowFeed.now * 1000) - 5_000) }
    private func drawing(_ meta: FlowMeta) -> OrderFlowDrawing {
        OrderFlowDrawing(store: feed.store, meta: meta, settings: settings, offset: feed.offset ?? 0, decimals: decimals, font: 11)
    }

    // MARK: - ladder

    private func ladder(_ meta: FlowMeta) -> some View {
        let spec = broker.flatMap { model.state?.specs[$0] }, now = OrderFlowFeed.now
        let gate = FlowGate(connected: model.account != nil && spec != nil, aligned: feed.aligner.ready(now), quoteAge: quote.map { max(0, now - Double($0.timeMs) / 1000) },
                            venuesLive: settings.venues.contains { feed.live.status[$0] == .live }, replaying: feed.replay != nil)
        let blocked = gate.reason, unit = FlowWords.unit(meta.sym), hi = feed.store.heat.last?.hi ?? 0
        let large = min(meta.lots(settings.largeLot), hi > 0 ? hi : Int.max)
        return Card("Depth ladder", note: gate.connected ? "Press a bid to draw a buy limit there, or an ask to draw a sell limit. It opens on your chart on \(model.accountName) for you to check. Nothing is sent from here."
                    : "Sizes at each price, in your chart\u{2019}s prices.") {
            if let blocked { ProblemLine(blocked) }
            if let book = feed.store.book {
                Grid(alignment: .trailing, horizontalSpacing: Theme.Space.s, verticalSpacing: 0) {
                    GridRow {
                        Text("Bid").gridColumnAlignment(.trailing); Text("Price"); Text("Ask"); Text("Traded"); Text("Delta")
                    }
                    .textRole(.labelM).foregroundStyle(Theme.textMuted).frame(minHeight: 24)
                    ForEach(book.levels, id: \.price) { row in
                        let price = FlowWords.price(meta.price(row.price) + (feed.offset ?? 0), decimals)
                        let best = book.bid > 0 && row.price == FlowSums.floor(book.bid, book.tick) ? "best bid" : book.ask > 0 && row.price == FlowSums.floor(book.ask, book.tick) ? "best ask" : ""
                        GridRow {
                            size(row.bid, row.bid >= large, meta, "Buy limit at \(price), \(FlowWords.size(row.bid, meta)) \(unit) bid", on: blocked == nil) { draw(row.price, true, meta) }
                            VStack(alignment: .trailing, spacing: 0) {
                                Text(price).textRole(.labelL)
                                if !best.isEmpty { Text(best).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                            }
                            size(row.ask, row.ask >= large, meta, "Sell limit at \(price), \(FlowWords.size(row.ask, meta)) \(unit) offered", on: blocked == nil) { draw(row.price, false, meta) }
                            VStack(alignment: .trailing, spacing: 0) {
                                Text(row.dayBuy + row.daySell > 0 ? FlowWords.size(row.dayBuy + row.daySell, meta) : "").textRole(.labelM)
                                if row.lateBuy + row.lateSell > 0 {
                                    Text("\(row.lateBuy > 0 ? "\u{25B2}\(FlowWords.short(row.lateBuy, meta)) " : "")\(row.lateSell > 0 ? "\u{25BC}\(FlowWords.short(row.lateSell, meta))" : "")").textRole(.bodyS)
                                }
                            }
                            Text(row.dayBuy == row.daySell ? "" : FlowWords.delta(row.dayBuy - row.daySell, meta)).textRole(.labelM)
                        }
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, minHeight: Theme.minTap * 0.8, alignment: .trailing)
                        .background(best.isEmpty ? Color.clear : Theme.surfaceRaised)
                    }
                }
                Text("Sizes in \(unit). \u{25C6} is \(FlowWords.number(settings.largeLot, most: 4)) \(unit) or more. Traded is today at that price, with the last minute under it.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            } else {
                Text(feed.replay == nil ? "The ladder fills in when the first order book arrives." : "The server keeps no order book for past times.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func size(_ lots: Int, _ large: Bool, _ meta: FlowMeta, _ spoken: String, on: Bool, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Text(lots > 0 ? "\(large ? "\u{25C6} " : "")\(FlowWords.size(lots, meta))" : " ").textRole(.labelL)
                .frame(minWidth: 54, minHeight: Theme.minTap * 0.8, alignment: .trailing).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!on)
        .accessibilityLabel(spoken)
    }

    /// A limit order drawn on the chart. The trader checks and sends it there.
    private func draw(_ whole: Int, _ buy: Bool, _ meta: FlowMeta) {
        guard let broker, let spec = model.state?.specs[broker], let quote, let account = model.account, let offset = feed.offset else { return }
        switch FlowLadder.price(whole, buy: buy, meta, offset: offset, step: spec.tickSize, digits: spec.digits, bid: quote.bid, ask: quote.ask) {
        case .failure(let why): note = why.message
        case .success(let price):
            note = nil
            router.open(draft: OrderDraft(symbol: broker, buy: buy, kind: "limit", entry: price, lots: ChartLots.read(broker, spec), account: account))
        }
    }

    // MARK: - footprint, profile and tape

    private func footprint(_ meta: FlowMeta) -> some View {
        let source = Array(feed.store.bars.suffix(240)), tick = source.last?.tick ?? 100
        let bars = settings.barMinutes == 1 ? source : FlowSums.merge(source, lasting: Int64(settings.barMinutes) * 60_000, tick: tick)
        return Card("Footprint") {
            chips(FlowSettings.Mode.allCases, settings.footprintMode, { $0.label }) { settings.footprintMode = $0 }
            chips([1, 5, 15, 60], settings.barMinutes, { $0 == 60 ? "1 hour" : "\($0) min" }) { settings.barMinutes = $0 }
            if bars.isEmpty { Text("Bars appear as trades come in, one a minute.").textRole(.bodyM).foregroundStyle(Theme.textMuted) } else {
                let d = drawing(meta)
                Canvas { ctx, size in d.footprint(ctx, size, bars) }.frame(height: 460).clipped()
                    .accessibilityElement().accessibilityLabel("Footprint. Last bar: \(FlowWords.signed(bars.last?.delta ?? 0, meta)) \(FlowWords.unit(meta.sym)) more bought than sold.")
            }
            Text("Each box is what sold \u{00D7} what bought at that price. The heavy outline is the busiest price. In Imbalance, \u{25B2} is buying at least \(FlowWords.number(settings.ratioPct / 100, most: 1)) times the selling one price below, \u{25BC} the reverse, and a band marks \(settings.stack) or more in a row.")
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
    }

    private func chips<T: Hashable>(_ all: [T], _ now: T, _ label: @escaping (T) -> String, _ set: @escaping (T) -> Void) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Theme.Space.s) { ForEach(all, id: \.self) { x in FilterChip(title: label(x), selected: x == now) { set(x) } } }
        }
    }

    private func profile(_ meta: FlowMeta) -> FlowProfile {
        let bars = settings.profileBars(feed.store.bars, visible: window.times(newest), now: newest)
        return FlowProfile(bars, tick: bars.last?.tick ?? 1)
    }

    private func profileCard(_ meta: FlowMeta) -> some View {
        let p = profile(meta)
        return Card("Volume profile") {
            chips(FlowSettings.Range.allCases, settings.profileRange, { $0.label }) { range in
                if range == .fixed, settings.profileTo <= settings.profileFrom { settings.profileTo = newest; settings.profileFrom = newest - 1_800_000 }
                settings.profileRange = range
            }
            if settings.profileRange == .fixed {
                FlowTime(label: "From", ms: $settings.profileFrom)
                FlowTime(label: "To", ms: $settings.profileTo)
            }
            if p.total == 0 {
                Text(settings.profileRange == .fixed ? "Choose a start and end inside the loaded hour." : "The profile fills in as trades come in.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            } else {
                let d = drawing(meta)
                Canvas { ctx, size in d.profile(ctx, size, p) }.frame(height: 380).clipped()
                    .accessibilityElement().accessibilityLabel("Volume profile. Busiest price \(p.busiest.map { FlowWords.price(meta.price($0) + (feed.offset ?? 0), decimals) } ?? "not known").")
                Text("Total \(FlowWords.size(p.total, meta)) \(FlowWords.unit(meta.sym)). Solid is bought, hatched is sold. The shaded band holds 70% of it. The dotted line on the heat is where the busiest price was as this built up.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func tape(_ meta: FlowMeta) -> some View {
        let rows = settings.tape(feed.store.prints, meta), unit = FlowWords.unit(meta.sym)
        func at(_ p: Int) -> String { FlowWords.price(meta.price(p) + (feed.offset ?? 0), decimals) }
        return Card("Smart tape") {
            NumberRow(label: "At least (\(unit))", value: settings.tapeMin) { settings.tapeMin = max(0, $0) }
            chips(FlowSettings.Side.allCases, settings.tapeSide, { $0.label }) { settings.tapeSide = $0 }
            chips([-1] + meta.venues.map(\.id), settings.tapeVenue, { $0 < 0 ? "All exchanges" : venue($0, meta) }) { settings.tapeVenue = $0 }
            if rows.isEmpty { Text("Trades of \(FlowWords.number(settings.tapeMin, most: 4)) \(unit) or more show here as they happen.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { _, p in
                    VStack(alignment: .leading, spacing: 0) {
                        HStack {
                            Text(p.bought ? "\u{25B2} Buy" : "\u{25BC} Sell").foregroundStyle(p.bought ? Theme.up : Theme.down).frame(width: 62, alignment: .leading)
                            Text("\(FlowWords.size(p.lots, meta)) \(unit)")
                            Spacer(minLength: Theme.Space.s)
                            Text(at(p.price))
                        }
                        .textRole(.labelL)
                        Text("\(FlowClock.full(p.ms)) \u{00B7} \(venue(p.venue, meta))\(meta.size(p.lots) >= settings.largeLot ? " \u{00B7} \u{25C6} Large" : "")\(p.levels >= 2 ? " \u{00B7} \u{00BB} swept \(p.levels) levels, \(at(p.low))\u{2013}\(at(p.high))" : "")")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    .monospacedDigit()
                    .padding(.vertical, 3)
                    .overlay(alignment: .bottom) { Theme.outline.frame(height: 0.5) }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    // MARK: - what it is lined up with

    private var chartPrice: Double? {
        let now = OrderFlowFeed.now
        if let quote, quote.bid > 0, quote.ask >= quote.bid { return abs(now - Double(quote.timeMs) / 1000) <= 10 ? (quote.bid + quote.ask) / 2 : nil }
        guard broker == nil, let close, now - close.at <= 10 else { return nil }
        return close.price
    }

    /// Keeps the broker's price coming, or reads the newest close when no account has this market.
    private func watch() async {
        guard phase.showsCharts else { return }
        while !Task.isCancelled {
            if let broker { try? await model.client?.watchChart(symbol: broker) } else if let client = hub.client,
                let bar = try? await client.marketBars(symbol: sym, timeframe: "M1", count: 2).last, Double(bar.time) > OrderFlowFeed.now - 180, bar.close > 0 {
                close = (bar.close, OrderFlowFeed.now)
            }
            try? await Task.sleep(nanoseconds: 8_000_000_000)
        }
    }

    private func readOffer() async {
        guard let client = hub.client, hub.signedIn else { problem = "Sign in to \(hub.brandName) to see order flow."; return }
        do {
            let now = try await client.flowOffer()
            if !now.markets.contains(sym), let first = now.markets.first { sym = first }
            offer = now
            problem = now.enabled ? nil : FlowRefusal.off.words
        } catch {
            if Task.isCancelled { return }
            problem = HubWords.problem(error, brand: hub.brandName)
        }
    }
}

/// The heat, with trades on it. Drag to look back, pinch to change how much shows.
private struct FlowHeatChart: View {
    var drawing: OrderFlowDrawing
    @Binding var window: FlowWindow
    @Binding var note: String?
    var now: Int64
    var building: [(t: Int64, price: Int)]
    @State private var start: FlowWindow?
    @State private var pinch: FlowWindow?

    var body: some View {
        GeometryReader { geo in
            Canvas { ctx, size in drawing.heat(ctx, size, window, newest: now, building: building) }
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 8).onChanged { g in
                    guard let centre = drawing.centre else { return }
                    let from = start ?? window
                    start = from
                    window.move(g.translation, from: from, newest: now, centre: centre)
                }.onEnded { _ in start = nil })
                .simultaneousGesture(MagnifyGesture().onChanged { g in
                    let from = pinch ?? window
                    pinch = from
                    window.zoom(g.magnification, from: from)
                }.onEnded { _ in pinch = nil })
                .simultaneousGesture(SpatialTapGesture().onEnded { note = drawing.words(at: $0.location, window, newest: now) })
                .onAppear { fit(geo.size) }
                .onChange(of: geo.size) { _, size in fit(size) }
        }
        .background(Theme.surface)
        .clipped()
        .accessibilityElement()
        .accessibilityLabel("Orders waiting at each price over time, with trades on top")
    }

    private func fit(_ size: CGSize) {
        window.size = CGSize(width: max(1, (size.width - OrderFlowDrawing.axis).rounded(.down)), height: max(1, (size.height - OrderFlowDrawing.below - 20).rounded(.down)))
    }
}

private struct FlowTime: View {
    var label: String
    @Binding var ms: Int64
    var body: some View {
        DatePicker(label, selection: Binding(get: { Date(timeIntervalSince1970: Double(ms) / 1000) }, set: { ms = Int64($0.timeIntervalSince1970 * 1000) })).frame(minHeight: Theme.minTap)
    }
}

private struct FlowReplayCard: View {
    @EnvironmentObject private var hub: HubModel
    @ObservedObject var feed: OrderFlowFeed
    var sym: String
    var venues: [Int]
    var res: Int
    var meta: FlowMeta
    @State private var from = Int64(OrderFlowFeed.now * 1000) - 1_800_000
    @State private var to = Int64(OrderFlowFeed.now * 1000)
    @State private var busy = false
    @State private var note: String?

    var body: some View {
        Card("Replay", note: "Plays a past time again, up to 6 hours. The heat and tape show that moment, not now.") {
            if let r = feed.replay {
                Text("\(FlowClock.full(r.at).prefix(8)), \(Int(r.progress * 100))% through").textRole(.titleM).monospacedDigit()
                Slider(value: Binding(get: { r.progress }, set: { feed.seek($0) })).accessibilityLabel("Place in the replay")
                HStack(spacing: Theme.Space.s) {
                    WideButton(r.playing ? "Pause" : "Play", .main) { if r.playing { feed.replay?.pause() } else { feed.replay?.play() } }
                    WideButton("Back to live") { feed.replay = nil; note = nil }
                }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) { ForEach(FlowReplay.speeds, id: \.self) { s in FilterChip(title: "\(s)\u{00D7}", selected: r.speed == s) { feed.replay?.speed = s } } }
                }
            } else {
                FlowTime(label: "From", ms: $from)
                FlowTime(label: "To", ms: $to)
                WideButton(busy ? "Loading\u{2026}" : "Load this time", .main) { Task { await load() } }.disabled(busy)
            }
            if let note { ProblemLine(note) }
        }
    }

    private func load() async {
        guard to > from else { note = "Choose an end after the start."; return }
        guard to - from <= FlowReplay.longest else { note = "Replay up to 6 hours at a time."; return }
        guard let client = hub.client else { return }
        busy = true
        note = nil
        defer { busy = false }
        do {
            let past = try await client.flowPast(sym, from: from, to: to, venues: venues, res: res)
            guard !Task.isCancelled, feed.live.meta?.sym == sym else { return }
            if past.frames.isEmpty { note = "Nothing was recorded in that time."; return }
            feed.replay = FlowReplay(past.frames, meta, from: from, to: to)
            if past.cut { note = "The server sent only the first part of that time." }
        } catch { note = HubWords.problem(error, brand: hub.brandName) }
    }
}

private struct FlowSettingsCard: View {
    @Binding var settings: FlowSettings
    var meta: FlowMeta

    var body: some View {
        let unit = FlowWords.unit(meta.sym)
        Card("Order-flow settings", note: "Kept on \(DeviceWords.this) for your sign-in.") {
            ForEach(meta.venues) { v in
                SwitchRow(v.label, isOn: Binding(get: { settings.venues.contains(v.id) }, set: { on in
                    let next = on ? Array(Set(settings.venues + [v.id])).sorted() : settings.venues.filter { $0 != v.id }
                    if !next.isEmpty { settings.venues = next }
                })).disabled(settings.venues == [v.id])
            }
            Picker("Heat detail in replay", selection: $settings.heatRes) {
                Text("Every second").tag(1000); Text("Every 5 seconds").tag(5000); Text("Every 15 seconds").tag(15000)
            }.frame(minHeight: Theme.minTap)
            SwitchRow("Fixed brightness", note: "Off, it follows what is waiting now.", isOn: $settings.fixedScale)
            if settings.fixedScale {
                NumberRow(label: "Faintest at (\(unit))", value: settings.fixedLo) { if $0 > 0, $0 < settings.fixedHi { settings.fixedLo = $0 } }
                NumberRow(label: "Brightest at (\(unit))", value: settings.fixedHi) { if $0 > settings.fixedLo { settings.fixedHi = $0 } }
            }
            NumberRow(label: "Smallest bubble (\(unit))", value: settings.bubbleMin) { settings.bubbleMin = max(0, $0) }
            NumberRow(label: "Large size (\(unit))", value: settings.largeLot) { settings.largeLot = max(0.0001, $0) }
            NumberRow(label: "Imbalance (times)", value: settings.ratioPct / 100) { settings.ratioPct = min(10_000, max(100, $0 * 100)) }
            Stepper("Imbalances in a row: \(settings.stack)", value: $settings.stack, in: 1...50).frame(minHeight: Theme.minTap)
        }
        Card("Marks on the heat", note: "They say what the order book showed, not what anyone meant by it.") {
            ForEach(FlowMarkKind.allCases, id: \.self) { kind in
                SwitchRow("\(kind.glyph) \(kind.label)", isOn: Binding(get: { !settings.hidden.contains(kind) }, set: { on in if on { settings.hidden.remove(kind) } else { settings.hidden.insert(kind) } }))
            }
        }
    }
}

/// What the exchange asks before its gold data is sent.
private struct FlowQuestionsForm: View {
    @EnvironmentObject private var hub: HubModel
    var done: () -> Void
    @State private var page: FlowQuestions?
    @State private var answers: [String: Bool] = [:]
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        Card("Gold order flow", note: FlowRefusal.certify.words) {
            if let page {
                ForEach(page.questions) { q in
                    VStack(alignment: .leading, spacing: Theme.Space.xs) {
                        Text(q.words).textRole(.bodyL).fixedSize(horizontal: false, vertical: true)
                        HStack(spacing: Theme.Space.s) {
                            FilterChip(title: "No", selected: answers[q.id] == false) { answers[q.id] = false }
                            FilterChip(title: "Yes", selected: answers[q.id] == true) { answers[q.id] = true }
                        }
                    }
                }
                WideButton(busy ? "Saving\u{2026}" : "Save my answers", .main) { Task { await send() } }
                    .disabled(busy || page.questions.contains { answers[$0.id] == nil })
            } else if problem == nil { ProgressView() }
            if let problem { ProblemLine(problem) }
        }
        .task {
            guard let client = hub.client else { return }
            do { page = try await client.flowQuestions() } catch { problem = HubWords.problem(error, brand: hub.brandName) }
        }
    }

    private func send() async {
        guard let client = hub.client else { return }
        busy = true
        defer { busy = false }
        do { if try await client.answerFlowQuestions(answers) { problem = nil; done() } else { problem = FlowQuestions.professional } }
        catch { problem = HubWords.problem(error, brand: hub.brandName) }
    }
}
