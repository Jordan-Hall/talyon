import DeskKit
import SwiftUI

private struct ToolLabel: View {
    var title: String
    var body: some View {
        Text(title).textRole(.labelL).foregroundStyle(Theme.textMuted)
            .padding(.horizontal, Theme.Space.m).frame(minHeight: Theme.minTap)
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(Theme.outline))
    }
}

/// Every tool there is to draw with, and undo.
struct DrawMenu: View {
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    @State private var clearing = false

    var body: some View {
        // The question is asked beside the button that opened the menu.
        Menu { DrawItems(feed: feed, desk: desk, clear: { clearing = true }) } label: {
            Image(systemName: "pencil.tip").font(.system(size: 19)).foregroundStyle(Theme.textMuted).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle())
        }
            .buttonStyle(.plain)
            .fixedSize()
            .accessibilityLabel("Draw on the chart")
            .help("Draw on the chart")
            .clearDrawings($clearing, feed, desk)
    }
}

extension View {
    @MainActor func clearDrawings(_ asking: Binding<Bool>, _ feed: ChartFeed, _ desk: ChartDesk) -> some View {
        confirmationDialog("Delete every drawing on this market?", isPresented: asking, titleVisibility: .visible) {
            Button("Delete them all", role: .destructive) { feed.picked = nil; feed.draw(desk) { _ in [] } }
            Button("Keep them", role: .cancel) {}
        } message: { Text("They go from every device you are signed in on. Undo brings them back while this chart is open.") }
    }
}

/// The items of the Draw menu: the same on the chart and in the Mac's menu bar.
struct DrawItems: View {
    @ObservedObject var feed: ChartFeed
    @ObservedObject var desk: ChartDesk
    var clear: () -> Void
    /// After a tool is taken: what is over the chart gets out of the way.
    var picked: () -> Void = {}

    var body: some View {
        ForEach(DrawingTool.allCases) { tool in
            Button { feed.take(tool, desk); picked() } label: { Label(tool.label, systemImage: tool.icon) }
        }
        Divider()
        Picker("Magnet", selection: $desk.magnet) { ForEach(Magnet.allCases, id: \.self) { Text($0.label).tag($0) } }
        Button("Undo") { feed.undo(desk) }.disabled(!feed.history.canUndo)
        Button("Redo") { feed.undo(desk, forward: true) }.disabled(!feed.history.canRedo)
        Divider()
        Button("Delete all drawings\u{2026}", role: .destructive, action: clear)
            .disabled(desk.live.drawn(on: feed.key?.symbol ?? "").isEmpty)
    }
}

// MARK: - under the chart

/// While a drawing is being made: what to press next.
struct ToolBar: View {
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed

    var body: some View {
        if let tool = feed.tool {
            HStack(spacing: Theme.Space.s) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(tool.label).textRole(.titleS)
                    Text(tool.ask(feed.points.count)).textRole(.bodyM).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                if !feed.points.isEmpty { Button("Back one") { feed.points.removeLast() }.frame(minHeight: Theme.minTap) }
                if tool == .path, feed.points.count > 1 { Button("Done") { feed.finish(desk) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap) }
                Button("Cancel") { feed.tool = nil; feed.points = []; feed.crosshair = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
        }
    }
}

/// The drawing that is chosen, and everything that can be changed about it.
struct DrawingBar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    var id: String

    private var drawing: ChartMarking? { desk.live.drawn(on: feed.key?.symbol ?? "").first { $0.id == id } }

    var body: some View {
        if let d = drawing {
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                HStack {
                    Text(d.name + (d.locked ? ", locked" : "")).textRole(.titleS)
                    Spacer()
                    Button("Delete", role: .destructive) { feed.erase(desk) }.frame(minHeight: Theme.minTap)
                    Button("Done") { feed.picked = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
                Text(d.locked ? "Unlock it to move it." : "Drag it to move it, or drag one of its points.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        Menu {
                            ForEach(ChartMarking.colours, id: \.hex) { colour in
                                Button { desk.ink = colour.hex; change(d) { $0.color = colour.hex } } label: { tick(colour.name, d.color.lowercased() == colour.hex) }
                            }
                        } label: { ToolLabel(title: "\(ChartMarking.colours.first { $0.hex == d.color.lowercased() }?.name ?? "Colour") \u{25BE}") }
                            .accessibilityLabel("Colour")
                        Menu {
                            ForEach([1, 2, 3, 4], id: \.self) { n in
                                Button { change(d) { $0.width = Double(n) } } label: { tick(["Thin", "Normal", "Thick", "Very thick"][n - 1], Int((d.width ?? 2).rounded()) == n) }
                            }
                        } label: { ToolLabel(title: "Line \u{25BE}") }
                            .accessibilityLabel("Line thickness")
                        if d.kind == .text { chip("Words") { feed.wording = d } }
                        if let alert { chip(alert.kind) { watch(alert.what) } }
                        let here = feed.key?.timeframe ?? "M15"
                        chip(d.timeframe.isEmpty ? "On every timeframe" : "Only on \(d.timeframe)") { change(d) { $0.timeframe = d.timeframe.isEmpty ? here : "" } }
                        chip(d.locked ? "Unlock" : "Lock") { change(d) { $0.locked.toggle() } }
                        chip("Copy") {
                            guard let kind = d.kind else { return }
                            // A little to the right, so there are two to see.
                            var copy = ChartMarking(tool: kind, points: d.points.map { DrawingPoint(time: $0.time + feed.seconds * 3, price: $0.price) }, color: d.color, text: d.text)
                            copy.width = d.width; copy.timeframe = d.timeframe
                            feed.put(copy, desk)
                            feed.picked = copy.id
                        }
                    }
                }
            }
        } else {
            HStack {
                Text("This drawing was deleted on another device.").textRole(.bodyM)
                Spacer()
                Button("Done") { feed.picked = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
        }
    }

    /// An alert on a line, level or zone. The MT5 account's engine watches it.
    private var alert: (kind: String, what: SmartAlert)? {
        guard !model.onPaper, model.client != nil, model.connected, let d = drawing, let key = feed.key,
              let made = SmartAlert(drawing: d, symbol: key.symbol, timeframe: key.timeframe) else { return nil }
        return (d.kind == .rect ? "Alert me in this zone" : "Alert me at this line", made)
    }

    private func watch(_ alert: SmartAlert) {
        guard let client = model.client else { return }
        let digits = model.state?.specs[alert.symbol]?.digits ?? 2
        Task {
            do {
                try await client.saveSmartAlert(alert)
                let allowed = await SmartAlertNotice.allow()
                feed.note = "Watching: \(alert.words(digits: digits)). It tells you once, while this app\u{2019}s MT5 connection is running." + (allowed ? "" : " Notifications are off for this app, so turn them on to be told.")
                feed.picked = nil
            } catch { feed.note = "The alert was not saved. \(model.describe(error))" }
        }
    }

    private func change(_ d: ChartMarking, _ edit: (inout ChartMarking) -> Void) {
        var next = d
        edit(&next)
        feed.put(next, desk)
    }
    private func chip(_ title: String, _ action: @escaping () -> Void) -> some View { FilterChip(title: title, selected: false, action: action) }
    @ViewBuilder private func tick(_ title: String, _ on: Bool) -> some View {
        if on { Label(title, systemImage: "checkmark") } else { Text(title) }
    }
}

/// The words of a text drawing.
struct WordsSheet: View {
    @EnvironmentObject private var desk: ChartDesk
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var feed: ChartFeed
    var drawing: ChartMarking
    @State private var text = ""

    var body: some View {
        let words = text.trimmingCharacters(in: .whitespacesAndNewlines)
        NavigationStack {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                TextField("Words on the chart", text: $text).fieldBox()
                WideButton("Save", .main) {
                    var next = drawing
                    next.text = String(words.prefix(200))
                    feed.put(next, desk)
                    feed.picked = next.id
                    dismiss()
                }
                .disabled(words.isEmpty)
                Spacer(minLength: 0)
            }
            .padding(Theme.Space.l)
            .navigationTitle("Text")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            .onAppear { text = drawing.text ?? "" }
        }
        .presentationDetents([.height(260), .large])
    }
}

/// Past candles played back, with a practice trade. Nothing here is an order.
struct ReplayBar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed

    var body: some View {
        if let r = feed.replay {
            let digits = model.state?.specs[feed.key?.symbol ?? ""]?.digits ?? ChartWords.digits(feed.bars.last?.close ?? 0)
            let now = feed.bars.indices.contains(r.cursor - 1) ? feed.bars[r.cursor - 1].close : 0
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                HStack {
                    Text("Bar replay").textRole(.titleS)
                    Text("\(r.cursor) of \(r.total)").textRole(.bodyS).foregroundStyle(Theme.textMuted).monospacedDigit()
                    Spacer()
                    Button("Stop") { feed.stopReplay(desk.live) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
                Slider(value: Binding(get: { Double(r.cursor) }, set: { to in feed.playBack(desk.live) { replay, _ in replay.playing = false; replay.go(to: Int(to)) } }),
                       in: 10...Double(max(r.total, 11)))
                    .accessibilityLabel("Candle").accessibilityValue("\(r.cursor) of \(r.total)")
                HStack(spacing: Theme.Space.s) {
                    WideButton(r.playing ? "Pause" : "Play", .main) { feed.playBack(desk.live) { replay, _ in replay.playing.toggle() } }.disabled(r.isAtEnd)
                    WideButton("+1") { step(1) }.disabled(r.isAtEnd).accessibilityLabel("One candle on")
                    WideButton("+5") { step(5) }.disabled(r.isAtEnd).accessibilityLabel("Five candles on")
                    Menu {
                        Picker("Speed", selection: Binding(get: { r.speed }, set: { speed in feed.playBack(desk.live) { replay, _ in replay.speed = speed } })) {
                            ForEach(ChartReplay.Speed.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                        }
                    } label: { ToolLabel(title: r.speed.rawValue + " \u{25BE}") }
                        .accessibilityLabel("Speed, \(r.speed.rawValue)")
                }
                HStack(spacing: Theme.Space.s) {
                    WideButton("\u{25BC} Practice sell") { feed.playBack(desk.live) { $0.open(false, at: $1) } }
                    if r.trade != nil { WideButton("Close") { feed.playBack(desk.live) { $0.close(at: $1) } } }
                    WideButton("\u{25B2} Practice buy") { feed.playBack(desk.live) { $0.open(true, at: $1) } }
                }
                Text(words(r, now, digits)).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                Text("Practice only. Real orders and live prices are off until you stop.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func step(_ n: Int) { feed.playBack(desk.live) { replay, _ in replay.playing = false; replay.step(n) } }

    private func words(_ r: ChartReplay, _ now: Double, _ digits: Int) -> String {
        var parts: [String] = []
        if let t = r.trade { parts.append("\(t.buy ? "Bought" : "Sold") at \(Format.price(t.entry, digits: digits)), now \(Format.signed(r.open(at: now), digits: digits)) in price.") }
        if r.closed > 0 { parts.append("\(r.closed) closed: \(Format.signed(r.banked, digits: digits)) in price.") }
        return parts.isEmpty ? "No practice trade yet." : parts.joined(separator: " ")
    }
}

// MARK: - beside the chart

/// Prices round the live one, and where this account's trades are.
struct LadderPanel: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var feed: ChartFeed
    var close: () -> Void

    var body: some View {
        let symbol = feed.key?.symbol ?? "", quote = feed.replay == nil ? model.quotes[symbol] : nil
        let step = TimeAtPrice.step(feed.bars), digits = model.state?.specs[symbol]?.digits ?? 2
        let rows = LadderRow.rows(bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, step: step)
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Price ladder").textRole(.titleS)
                Spacer()
                Button(action: close) { Image(systemName: "xmark").frame(width: Theme.minTap, height: Theme.minTap) }
                    .buttonStyle(.plain).foregroundStyle(Theme.textMuted).accessibilityLabel("Close the price ladder")
            }
            if rows.isEmpty { Text(feed.replay == nil ? "Waiting for a live price." : "Off during bar replay.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(rows) { row in
                        let marks = (row.bid ? ["Bid"] : []) + (row.ask ? ["Ask"] : []) + trades(at: row.price, step, symbol)
                        HStack {
                            Text(Format.price(row.price, digits: digits)).textRole(.labelL).monospacedDigit()
                            Spacer(minLength: Theme.Space.s)
                            Text(marks.joined(separator: ", ")).textRole(.labelM)
                        }
                        .padding(.horizontal, Theme.Space.s)
                        .frame(minHeight: 28)
                        .background(marks.isEmpty ? Color.clear : Theme.surfaceRaised)
                        .overlay(alignment: .bottom) { Theme.outline.frame(height: 0.5) }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            Text("Brokers send no sizes, so none are shown.").textRole(.bodyS).foregroundStyle(Theme.textMuted).padding(.vertical, Theme.Space.xs)
        }
        .padding(.horizontal, Theme.Space.s)
        .background(Theme.surface)
    }

    private func trades(at price: Double, _ step: Double, _ symbol: String) -> [String] {
        guard let state = model.state else { return [] }
        let mine = state.positions.filter { $0.symbol == symbol }.map { ManagedTrade(position: $0) } + state.orders.filter { $0.symbol == symbol }.map { ManagedTrade(order: $0) }
        func near(_ p: Double) -> Bool { p > 0 && abs(p - price) <= step / 2 }
        return [(mine.contains { near($0.entry) }, "Entry"), (mine.contains { near($0.sl) }, "Stop"), (mine.contains { near($0.tp) }, "Target")].filter { $0.0 }.map { $0.1 }
    }
}

// MARK: - saved views

struct ViewsSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    var index: Int
    @State private var name = ""
    @State private var renaming: ChartView?
    @State private var newName = ""
    @State private var deleting: ChartView?
    @State private var link = ""
    @State private var note: String?
    @State private var busy = false
    @State private var shared: (id: String, url: URL)?

    private var cell: ChartDesk.Cell { desk.cells.indices.contains(index) ? desk.cells[index] : ChartDesk.Cell(market: "XAUUSD", timeframe: "M15") }
    private var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    var body: some View {
        NavigationStack {
            List {
                if let note { Text(note).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                Section("Save this chart") {
                    TextField("Name", text: $name)
                    WideButton("Save as a new view", .main) { save() }.disabled(trimmed(name).isEmpty)
                    Text("Keeps the market, timeframe, style, studies, scripts and drawings.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                Section("Saved views") {
                    if desk.live.views.isEmpty { Text("None yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    ForEach(desk.live.views) { view in row(view) }
                }
                Section("Open a shared chart") {
                    TextField("Link or code", text: $link).asTyped()
                    WideButton("Open") { openShared() }.disabled(trimmed(link).isEmpty || busy || !hub.signedIn)
                    if !hub.signedIn { Text("Sign in to share charts and open shared ones.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                }
            }
            .navigationTitle("Saved views")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .alert("Rename this view", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming) { view in
            TextField("Name", text: $newName)
            Button("Rename") { if !trimmed(newName).isEmpty { put(view.named(String(trimmed(newName).prefix(80)))) } }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog("Delete this view?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { view in
            Button("Delete", role: .destructive) { desk.change { live in live.views.removeAll { $0.id == view.id }; if live.viewId == view.id { live.viewId = nil } } }
            Button("Keep it", role: .cancel) {}
        } message: { Text("\($0.name) goes from every device you are signed in on. The chart itself stays as it is.") }
    }

    private func row(_ view: ChartView) -> some View {
        HStack {
            Button { open(view) } label: {
                VStack(alignment: .leading, spacing: 2) {
                    Text((view.id == desk.live.viewId ? "\u{2713} " : "") + view.name).textRole(.bodyL).foregroundStyle(Theme.text)
                    Text("\(marketName(view.symbol)), \(ChartWords.timeframe(view.timeframe)). \(view.about)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if let shared, shared.id == view.id { ShareLink(item: shared.url) { Image(systemName: "square.and.arrow.up") }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap) }
            Menu {
                Button("Open") { open(view) }
                Button("Save this chart over it") {
                    put(ChartView.of(desk.live, name: view.name, symbol: cell.market, timeframe: cell.timeframe, nowMs: nowMs, over: view))
                    note = "Saved over \(view.name)."
                }
                Button("Rename\u{2026}") { newName = view.name; renaming = view }
                Button("Share a link\u{2026}") { share(view) }.disabled(!hub.signedIn || busy)
                Button("Delete\u{2026}", role: .destructive) { deleting = view }
            } label: { Image(systemName: "ellipsis").frame(width: Theme.minTap, height: Theme.minTap) }
                .accessibilityLabel("More for \(view.name)")
        }
    }

    private func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func put(_ view: ChartView) {
        desk.change { live in if let i = live.views.firstIndex(where: { $0.id == view.id }) { live.views[i] = view } else { live.views.append(view) } }
    }

    private func save() {
        let view = ChartView.of(desk.live, name: String(trimmed(name).prefix(80)), symbol: cell.market, timeframe: cell.timeframe, nowMs: nowMs)
        put(view)
        desk.change { $0.viewId = view.id }
        note = "Saved as \(view.name)."
        name = ""
    }

    private func open(_ view: ChartView) {
        desk.change { $0 = view.opened(over: $0) }
        if desk.cells.indices.contains(index) { desk.cells[index] = ChartDesk.Cell(market: model.markets.label(view.symbol), timeframe: view.timeframe) }
        dismiss()
    }

    private func share(_ view: ChartView) {
        guard let client = hub.client, !busy else { return }
        busy = true
        Task {
            do {
                let url = try await client.shareChartView(view)
                shared = (view.id, url)
                note = "Anyone in \(Theme.brand.name) with this link can look at \(view.name). It shows the chart as it is now: \(url.absoluteString)"
            } catch { note = "It was not shared. \(ConnectionWords.of(error))" }
            busy = false
        }
    }

    private func openShared() {
        guard let client = hub.client, let slug = ChartView.slug(link) else { note = "That is not a link to a shared chart."; return }
        busy = true
        Task {
            do {
                let found = try await client.sharedChartView(slug)
                put(found.view)
                name = ""; link = ""
                note = "\(found.view.name), from \(found.owner), is in your saved views. Press it to open it."
            } catch { note = ConnectionWords.of(error) }
            busy = false
        }
    }
}

// MARK: - two orders

/// The order that is drawn, sent as two.
struct ManyOrdersSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var feed: ChartFeed
    @State private var kind = ManyOrders.Kind.zone
    @State private var text = ""
    @State private var plan: [OrderDraft]?
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    ChoiceList(options: ManyOrders.Kind.allCases.map { (value: $0, label: $0.label) }, selection: $kind)
                    Text(kind.about).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    TextField(kind.field, text: $text).keys(.decimal).fieldBox().accessibilityLabel(kind.field)
                    if let problem { ProblemLine(problem) }
                    WideButton(busy ? "Working it out\u{2026}" : "Look at the two orders", .main) { work() }.disabled(busy || feed.draft == nil)
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle("Place as two orders")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            .onChange(of: kind) { _, _ in problem = nil }
        }
        .confirmationDialog("Place these two orders?", isPresented: Binding(get: { plan != nil }, set: { if !$0 { plan = nil } }), titleVisibility: .visible, presenting: plan) { orders in
            Button("Place both") { ChartSend.both(orders, linked: kind == .pair, feed, model); dismiss() }
            Button("Don\u{2019}t send", role: .cancel) {}
        } message: { orders in Text(orders.map(line).joined(separator: "\n") + "\nOn \(model.accountName).") }
    }

    private func line(_ d: OrderDraft) -> String {
        let digits = model.state?.specs[d.symbol]?.digits ?? 2
        func price(_ p: Double) -> String { Format.price(p, digits: digits) }
        return "\(d.buy ? "\u{25B2}" : "\u{25BC}") \(ChartOrder.words(d)) \(Format.volume(d.lots))\(d.isMarket ? "" : " at \(price(d.entry))"), \(d.sl > 0 ? "stop \(price(d.sl))" : "no stop"), \(d.tp > 0 ? "target \(price(d.tp))" : "no target")."
    }

    private func work() {
        guard let draft = feed.draft, let spec = model.state?.specs[draft.symbol], let quote = model.quotes[draft.symbol] else { problem = "Waiting for a live price."; return }
        let rule = model.stopRule(draft.symbol)
        let typed = TypedNumber.read(text).map { ChartOrder.at($0, spec.digits) }
        if let why = model.tradingLocked ?? ChartOrder.problem(draft, bid: quote.bid, ask: quote.ask, spec: spec, stopRule: rule) ?? ManyOrders.problem(kind, draft, second: typed, spec: spec) { problem = why; return }
        guard let second = typed else { return }
        func show(_ orders: [OrderDraft]) {
            // Each one has to be right by itself.
            if let why = orders.compactMap({ ChartOrder.problem($0, bid: quote.bid, ask: quote.ask, spec: spec, stopRule: rule) }).first { problem = why } else { problem = nil; plan = orders }
        }
        switch kind {
        case .pair: show([draft, ManyOrders.opposite(draft, at: second, bid: quote.bid, ask: quote.ask, digits: spec.digits)])
        case .targets:
            guard let (one, two) = ManyOrders.halves(draft.lots, spec) else { return }
            var a = draft, b = draft
            a.lots = one; b.lots = two; b.tp = second
            show([a, b])
        case .zone:
            guard let client = model.client, let risk = ChartOrder.money(draft, .stop, spec).map(abs), risk > 0 else { problem = "Your broker has not said what this market is worth, so the risk cannot be shared."; return }
            busy = true
            Task {
                do { show(try ManyOrders.zone(try await client.splitZone(try ManyOrders.zoneBody(draft, second: second, risk: risk)), draft, bid: quote.bid, ask: quote.ask)) } catch { problem = model.describe(error) }
                busy = false
            }
        }
    }
}

/// Waiting orders that cancel each other, and linking two that are there already.
struct LinkedOrdersCard: View {
    @EnvironmentObject private var model: AppModel
    var orders: [CoreOrder]
    @State private var groups: [LinkedOrders] = []
    @State private var first: Int64 = 0
    @State private var second: Int64 = 0
    @State private var note: String?
    @State private var busy = false

    private var live: [LinkedOrders] { groups.filter { g in !g.completed && orders.contains { $0.ticket == g.first } && orders.contains { $0.ticket == g.second } } }
    private var free: [CoreOrder] { orders.filter { o in !live.contains { $0.first == o.ticket || $0.second == o.ticket } } }

    var body: some View {
        if model.client != nil, !model.onPaper, orders.count > 1 || !live.isEmpty {
            Card("One cancels the other", note: "When one of two linked orders fills, the engine cancels the other. The app\u{2019}s engine has to be running for that.") {
                if let note { Text(note).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                ForEach(live) { g in
                    HStack {
                        Text("\(name(g.first))\nand \(name(g.second))").textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: Theme.Space.s)
                        Button("Unlink") { act("Unlinked. Both orders stay.") { try await $0.unlinkOrders(g.id) } }.frame(minHeight: Theme.minTap).disabled(busy)
                    }
                }
                if free.count > 1 {
                    pick("First order", $first, free)
                    let others = free.filter { o in o.ticket != first && o.symbol == free.first { $0.ticket == first }?.symbol }
                    pick("Second order", $second, others)
                    WideButton("Link them") {
                        guard let symbol = orders.first(where: { $0.ticket == first })?.symbol else { return }
                        let a = first, b = second
                        act("Linked. When one fills, the other is cancelled.") { try await $0.linkOrders(try LinkedOrders.body(symbol: symbol, a, b, nowMs: Int64(Date().timeIntervalSince1970 * 1000))) }
                    }
                    .disabled(busy || first == 0 || !others.contains { $0.ticket == second })
                }
            }
            .task(id: orders.map(\.ticket)) { await read() }
        }
    }

    private func name(_ ticket: Int64) -> String {
        guard let o = orders.first(where: { $0.ticket == ticket }) else { return "Order \(ticket)" }
        let t = ManagedTrade(order: o)
        return "\(Format.directionTag(t.direction)) \(Format.volume(t.volume)) \(marketName(model.markets.label(o.symbol))) at \(Format.price(t.entry, digits: model.state?.specs[o.symbol]?.digits ?? 2))"
    }
    private func pick(_ title: String, _ to: Binding<Int64>, _ list: [CoreOrder]) -> some View {
        Picker(title, selection: to) {
            Text("Choose").tag(Int64(0))
            ForEach(list, id: \.ticket) { Text(name($0.ticket)).tag($0.ticket) }
        }
        .frame(minHeight: Theme.minTap)
    }
    private func read() async { if let client = model.client, let list = try? await client.linkedOrders() { groups = list } }
    private func act(_ done: String, _ work: @escaping (DeskClient) async throws -> Void) {
        guard let client = model.client, !busy else { return }
        busy = true
        Task {
            do { try await work(client); note = done; first = 0; second = 0 } catch { note = model.describe(error) }
            await read()
            busy = false
        }
    }
}
