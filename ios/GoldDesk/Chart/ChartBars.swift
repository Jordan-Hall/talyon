import DeskKit
import SwiftUI

/// Everything under (or over) the chart that has to do with an order: Buy and
/// Sell, the order being drawn, the lines being moved, and the study being placed.
struct ChartActionBar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @ObservedObject var feed: ChartFeed
    /// Whether Buy and Sell are shown here when nothing else is.
    var buySell: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            if let note = feed.note { NoteRow(text: note) { feed.note = nil } }
            if let buy = feed.placing {
                HStack {
                    Text("Press the price to \(buy ? "buy" : "sell") at. \(buy ? "Below the price now is a limit, above it a stop." : "Above the price now is a limit, below it a stop.")")
                        .textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: Theme.Space.s)
                    Button("Cancel") { feed.placing = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
            } else if feed.tool != nil {
                ToolBar(feed: feed)
            } else if feed.draft != nil {
                DraftBar(feed: feed)
            } else if feed.change != nil {
                ChangeBar(feed: feed)
            } else if let id = feed.selected {
                PlaceBar(feed: feed, id: id)
            } else if let id = feed.picked {
                DrawingBar(feed: feed, id: id)
            } else if feed.replay != nil {
                ReplayBar(feed: feed)
            } else if buySell {
                BuySellBar(feed: feed)
            }
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.vertical, Theme.Space.xs)
        .sheet(item: $feed.wording) { WordsSheet(feed: feed, drawing: $0).environmentObject(desk).sheetRoom(width: 420, height: 260) }
        .confirmationDialog(feed.asked.map { "\(Format.direction($0.direction)) \(Format.volume($0.volume)) \(marketName(model.markets.label($0.symbol)))" } ?? "",
                            isPresented: Binding(get: { feed.asked != nil }, set: { if !$0 { feed.asked = nil } }), titleVisibility: .visible, presenting: feed.asked) { trade in
            if model.tradingLocked == nil, trade.editablePending {
                if trade.sl <= 0 { Button("Add a stop to drag") { add(.stop, to: trade) } }
                if trade.tp <= 0 { Button("Add a target to drag") { add(.target, to: trade) } }
            }
            Button("Open on Trades") { router.open(.trades) }
            Button("Close this", role: .cancel) {}
        }
    }

    private func add(_ line: OrderLine, to trade: ManagedTrade) {
        let scale = feed.view.scale(feed.shown), digits = model.state?.specs[trade.symbol]?.digits ?? 2
        let quote = model.quotes[trade.symbol]
        let current = feed.change.flatMap { $0.trade.id == trade.id ? $0 : nil } ?? TradeLineChange(trade)
        feed.draft = nil
        feed.change = current.adding(line, now: (trade.buy ? quote?.bid : quote?.ask) ?? 0, range: scale.upperBound - scale.lowerBound, digits: digits)
    }
}

struct NoteRow: View {
    var text: String
    var close: () -> Void
    var body: some View {
        HStack(alignment: .top) {
            Text(text).textRole(.bodyM).fixedSize(horizontal: false, vertical: true).padding(.top, 12)
            Spacer(minLength: 0)
            Button(action: close) { Image(systemName: "xmark").frame(width: Theme.minTap, height: Theme.minTap) }
                .buttonStyle(.plain).foregroundStyle(Theme.textMuted).accessibilityLabel("Close this message")
        }
    }
}

// MARK: - Buy and Sell

struct BuySellBar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @ObservedObject var feed: ChartFeed
    @State private var lots = 0.01
    @State private var asking: OrderDraft?
    @State private var sizing = false
    @State private var setting = false
    @State private var quick = QuickOrder()

    /// The size sheet asked for the full settings: one sheet cannot open from under another.
    @State private var toSetting = false

    private var symbol: String { feed.key?.symbol ?? "" }
    private var spec: CoreSpec? { model.state?.specs[symbol] }
    private var quote: CoreTick? { model.quotes[symbol] }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            HStack(spacing: Theme.Space.s) {
                side(false)
                Button { if quick.size == .lots { sizing = true } else { setting = true } } label: {
                    VStack(spacing: 0) {
                        Text(sizeText).textRole(.titleM)
                        Text("\(quick.caption(oneClick: desk.oneClick(model.account))) \u{25BE}").textRole(.labelS).foregroundStyle(Theme.textMuted)
                    }
                    .lineLimit(1)
                    .frame(minWidth: 58, minHeight: Theme.minTap)
                }
                .buttonStyle(.bordered)
                .accessibilityLabel("Size \(sizeText), \(quick.caption(oneClick: desk.oneClick(model.account)))")
                side(true)
            }
            if let locked = model.tradingLocked {
                Button { router.open(.accounts) } label: {
                    Text("\(locked) \u{203A}").textRole(.bodyS).frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                }
                .buttonStyle(.plain).foregroundStyle(Theme.textMuted)
            }
        }
        .task(id: "\(symbol)|\(spec != nil)") { read() }
        .onReceive(NotificationCenter.default.publisher(for: QuickOrders.changed)) { _ in read() }
        .sheet(isPresented: $sizing, onDismiss: { if toSetting { toSetting = false; setting = true } }) {
            SizeSheet(lots: $lots, spec: spec, more: { toSetting = true; sizing = false }).onDisappear { ChartLots.keep(lots, symbol) }.sheetRoom(width: 420, height: 360)
        }
        .sheet(isPresented: $setting) { QuickOrderSheet(symbol: symbol).environmentObject(model).sheetRoom(width: 460, height: 620) }
        .confirmationDialog(asking.map { "\($0.buy ? "Buy" : "Sell") \(Format.volume($0.lots)) \(marketName(model.markets.label($0.symbol))) now?" } ?? "",
                            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking) { draft in
            Button("\(draft.buy ? "Buy" : "Sell") \(Format.volume(draft.lots)) at the market") { ChartSend.order(draft, feed, model) }
            Button("Don\u{2019}t send", role: .cancel) {}
        } message: { draft in
            Text("On \(model.accountName), at the price when it arrives. \(levels(draft))")
        }
    }

    private var sizeText: String {
        switch quick.size {
        case .lots: return Format.volume(lots)
        case .percent: return "\(Format.volume(quick.percent ?? 0))%"
        case .cash: return Format.volume(quick.cash ?? 0)
        }
    }

    private func read() { lots = ChartLots.read(symbol, spec); quick = QuickOrders.read(symbol) }

    private func levels(_ d: OrderDraft) -> String {
        let digits = spec?.digits ?? 2
        let stop = d.sl > 0 ? "Stop \(Format.price(d.sl, digits: digits))" : "It has no stop"
        return d.tp > 0 ? "\(stop), target \(Format.price(d.tp, digits: digits))." : "\(stop)."
    }

    private func side(_ buy: Bool) -> some View {
        let price = buy ? quote?.ask : quote?.bid
        let on = model.tradingLocked == nil && (price ?? 0) > 0 && !feed.sending && spec != nil
        let face = VStack(spacing: 0) {
            Text(buy ? "\u{25B2} Buy" : "\u{25BC} Sell").textRole(.labelL)
            Text(price.map { Format.price($0, digits: spec?.digits ?? 2) } ?? "\u{2014}").textRole(.titleM)
        }
        .foregroundStyle(Theme.background)
        .frame(maxWidth: .infinity, minHeight: Theme.minTap + 4)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(buy ? Theme.up : Theme.down))
        .opacity(on ? 1 : 0.45)
        return face.modifier(PressOrDrag(buy: buy, on: on) { press(buy) })
    }

    private func press(_ buy: Bool) {
        guard let account = model.account, let quote, let spec else { return }
        var draft = OrderDraft(symbol: symbol, buy: buy, kind: "market", entry: buy ? quote.ask : quote.bid, lots: lots, account: account)
        // The stop and target the trader set up for this market, if any.
        switch quick.plan(buy: buy, entry: draft.entry, lots: lots, equity: model.state?.equity ?? 0, spec: spec) {
        case let .order(plan): draft.lots = plan.lots; draft.sl = plan.sl; draft.tp = plan.tp
        case let .not(why): feed.note = "Nothing was sent. \(why)"; return
        }
        // Only the trader's own rule asks for a stop. Then the order is drawn, to add one.
        if draft.sl == 0, model.stopRule(symbol) != nil { feed.draft = draft; return }
        if let why = ChartOrder.problem(draft, bid: quote.bid, ask: quote.ask, spec: spec, stopRule: nil) { feed.note = "Nothing was sent. \(why)"; return }
        if desk.oneClick(account) { ChartSend.order(draft, feed, model) } else { asking = draft }
    }
}

/// Buy and Sell on the chart itself, out of the way while something else is being done there.
struct OnChartBar: View {
    @ObservedObject var feed: ChartFeed

    var body: some View {
        if !feed.isBusy, feed.selected == nil {
            BuySellBar(feed: feed).frame(maxWidth: 270).padding(Theme.Space.s)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.panel).fill(Theme.surface.opacity(0.9)))
                .padding(.leading, Theme.Space.xs)
                .padding(.bottom, ChartFrame.foot + Theme.Space.xs)
        }
    }
}

/// The one way an order leaves the chart.
enum ChartSend {
    @MainActor static func order(_ draft: OrderDraft, _ feed: ChartFeed, _ model: AppModel) {
        send(draft, feed) { await model.place(draft) }
    }
    @MainActor static func both(_ drafts: [OrderDraft], linked: Bool, _ feed: ChartFeed, _ model: AppModel) {
        guard let first = drafts.first else { return }
        send(first, feed) { await model.placeBoth(drafts, linked: linked) }
    }

    @MainActor private static func send(_ draft: OrderDraft, _ feed: ChartFeed, _ work: @escaping @MainActor () async -> Placed) {
        guard !feed.sending else { return }
        guard feed.replay == nil else { feed.note = ChartReplay.blocked; return }
        feed.sending = true
        feed.note = "Sending\u{2026}"
        Task {
            let result = await work()
            feed.note = result.words
            feed.sending = false
            // One that may be in is not left on the chart to be sent twice.
            if case .refused = result { return }
            if feed.draft?.symbol == draft.symbol { feed.draft = nil }
        }
    }
}

struct SizeSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Binding var lots: Double
    var spec: CoreSpec?
    /// Opens "Size, stop and target", where there is one.
    var more: (() -> Void)?
    @State private var text = ""

    init(lots: Binding<Double>, spec: CoreSpec?, more: (() -> Void)? = nil) { _lots = lots; self.spec = spec; self.more = more }

    private var typed: Double? { TypedNumber.read(text) }
    private var problem: String? {
        guard let typed, typed > 0 else { return "Type a size in lots." }
        guard let spec else { return nil }
        guard abs(ChartOrder.brokerLots(typed, spec) - typed) < 1e-8 else {
            return "Your broker takes \(Format.volume(spec.volumeMin)) to \(Format.volume(spec.volumeMax)) lots, in steps of \(Format.volume(spec.volumeStep))."
        }
        return nil
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                TextField("Lots", text: $text).keys(.decimal).fieldBox().accessibilityLabel("Size in lots")
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        ForEach([0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1], id: \.self) { n in
                            FilterChip(title: Format.volume(n), selected: typed == n) { text = Format.volume(n) }
                        }
                    }
                }
                if let problem { ProblemLine(problem) }
                WideButton("Use this size", .main) { if let typed { lots = typed; dismiss() } }.disabled(problem != nil)
                if let more { WideButton("Size, stop and target\u{2026}", action: more) }
                Spacer(minLength: 0)
            }
            .padding(Theme.Space.l)
            .navigationTitle("Size")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            .onAppear { text = Format.volume(lots) }
        }
        .presentationDetents([.height(380), .large])
    }
}

// MARK: - the order being drawn

struct DraftBar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    @State private var asking = false
    @State private var sizing = false
    @State private var asTwo = false
    /// The price being typed. It is not the order's price until Done.
    @FocusState private var typing: OrderLine?

    var body: some View {
        if let draft = feed.draft {
            let spec = model.state?.specs[draft.symbol], quote = model.quotes[draft.symbol]
            let digits = spec?.digits ?? 2
            VStack(alignment: .leading, spacing: Theme.Space.s) {
                HStack {
                    Text("\(draft.buy ? "\u{25B2}" : "\u{25BC}") \(ChartOrder.words(draft))").textRole(.titleM)
                    Spacer()
                    Button("\(Format.volume(draft.lots)) lots") { sizing = true }.frame(minHeight: Theme.minTap)
                    Button("Cancel") { feed.draft = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap).disabled(feed.sending)
                }
                if !draft.isMarket { PriceEdit(label: "Entry", line: .entry, typing: $typing, price: draft.entry, digits: digits, set: { move(.entry, $0, digits) }) }
                if draft.sl > 0 { PriceEdit(label: "Stop", line: .stop, typing: $typing, price: draft.sl, digits: digits, note: money(draft, .stop, spec), set: { move(.stop, $0, digits) }, remove: { feed.draft?.sl = 0 }) }
                if draft.tp > 0 { PriceEdit(label: "Target", line: .target, typing: $typing, price: draft.tp, digits: digits, note: money(draft, .target, spec), set: { move(.target, $0, digits) }, remove: { feed.draft?.tp = 0 }) }
                HStack(spacing: Theme.Space.s) {
                    if draft.sl == 0 { WideButton("+ Stop") { add(.stop, digits) } }
                    if draft.tp == 0 { WideButton("+ Target") { add(.target, digits) } }
                }
                PresetMenu(feed: feed)
                let problem = wrong(draft, spec, quote)
                if typing != nil { Text("Press Done to use the price you typed.").textRole(.bodyM) } else if let problem { ProblemLine(problem) }
                WideButton(feed.sending ? "Sending\u{2026}" : "\(ChartOrder.words(draft)) \(Format.volume(draft.lots))", .main) {
                    if desk.oneClick(draft.account) { ChartSend.order(draft, feed, model) } else { asking = true }
                }
                // Pressing a button leaves the field as it is: a typed price must never be passed over.
                .disabled(problem != nil || feed.sending || typing != nil)
                Button("Place as two orders\u{2026}") { asTwo = true }.textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    .disabled(feed.sending || typing != nil)
            }
            .sheet(isPresented: $asTwo) { ManyOrdersSheet(feed: feed).environmentObject(model).sheetRoom(width: 460, height: 460) }
            .sheet(isPresented: $sizing) {
                SizeSheet(lots: Binding(get: { feed.draft?.lots ?? draft.lots }, set: { feed.draft?.lots = $0; ChartLots.keep($0, draft.symbol) }), spec: spec)
                    .sheetRoom(width: 420, height: 320)
            }
            .confirmationDialog("\(ChartOrder.words(draft)) \(Format.volume(draft.lots)) \(marketName(model.markets.label(draft.symbol)))?", isPresented: $asking, titleVisibility: .visible) {
                // As it is drawn now, not as it was when the question opened.
                Button("Place it") { if let now = feed.draft { ChartSend.order(now, feed, model) } }
                Button("Don\u{2019}t send", role: .cancel) {}
            } message: { Text(review(draft, digits)) }
        }
    }

    private func review(_ d: OrderDraft, _ digits: Int) -> String {
        let at = d.isMarket ? "At the price when it arrives" : "At \(Format.price(d.entry, digits: digits))"
        let stop = d.sl > 0 ? "stop \(Format.price(d.sl, digits: digits))" : "no stop"
        let target = d.tp > 0 ? "target \(Format.price(d.tp, digits: digits))" : "no target"
        return "\(at), \(stop), \(target). On \(model.accountName)."
    }

    private func wrong(_ d: OrderDraft, _ spec: CoreSpec?, _ quote: CoreTick?) -> String? {
        if d.account != model.account { return AppModel.otherAccount(d.account) }
        if let locked = model.tradingLocked { return locked }
        guard let spec else { return "Waiting for the broker\u{2019}s details for this market." }
        return ChartOrder.problem(d, bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, spec: spec, stopRule: model.stopRule(d.symbol))
    }

    private func money(_ d: OrderDraft, _ line: OrderLine, _ spec: CoreSpec?) -> String {
        spec.flatMap { ChartOrder.money(d, line, $0) }.map { Format.money($0, currency: model.state?.currency ?? "") } ?? ""
    }
    private func move(_ line: OrderLine, _ price: Double, _ digits: Int) {
        guard let d = feed.draft else { return }
        let quote = model.quotes[d.symbol]
        feed.draft = ChartOrder.move(d, line, to: price, bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, digits: digits)
    }
    private func add(_ line: OrderLine, _ digits: Int) {
        guard let d = feed.draft else { return }
        let scale = feed.view.scale(feed.shown)
        feed.draft = ChartOrder.addLine(d, line, range: scale.upperBound - scale.lowerBound, digits: digits)
    }
}

/// A price that can be typed as well as dragged.
struct PriceEdit: View {
    var label: String
    var line: OrderLine
    var typing: FocusState<OrderLine?>.Binding
    var price: Double
    var digits: Int
    var note = ""
    var set: (Double) -> Void
    var remove: (() -> Void)?
    @State private var text = ""

    init(label: String, line: OrderLine, typing: FocusState<OrderLine?>.Binding, price: Double, digits: Int, note: String = "", set: @escaping (Double) -> Void, remove: (() -> Void)? = nil) {
        self.label = label; self.line = line; self.typing = typing; self.price = price; self.digits = digits; self.note = note; self.set = set; self.remove = remove
    }

    private var isTyping: Bool { typing.wrappedValue == line }

    var body: some View {
        HStack(spacing: Theme.Space.s) {
            Text(label).textRole(.bodyM).frame(width: 52, alignment: .leading)
            TextField(label, text: $text).keys(.decimal).focused(typing, equals: line).fieldBox().frame(maxWidth: 140)
            Text(note).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(1).minimumScaleFactor(0.8)
            Spacer(minLength: 0)
            if isTyping {
                Button("Done") { typing.wrappedValue = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            } else if let remove {
                Button(action: remove) { Image(systemName: "xmark").frame(width: Theme.minTap, height: Theme.minTap) }
                    .buttonStyle(.plain).foregroundStyle(Theme.textMuted).accessibilityLabel("Remove the \(label.lowercased())")
            }
        }
        .onAppear { text = Format.number(price, digits: digits) }
        .onChange(of: price) { _, now in if !isTyping { text = Format.number(now, digits: digits) } }
        .onChange(of: isTyping) { _, now in
            guard !now else { return }
            if let typed = TypedNumber.read(text), typed > 0, typed != price { set(typed) }
            text = Format.number(price, digits: digits)
        }
    }
}

// MARK: - lines of a trade being moved

struct ChangeBar: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var feed: ChartFeed

    var body: some View {
        if let change = feed.change {
            let digits = model.state?.specs[change.trade.symbol]?.digits ?? 2
            // While it is being sent, only its answer counts.
            let problem = feed.sending ? nil : wrong(change)
            VStack(alignment: .leading, spacing: Theme.Space.s) {
                Text("\(Format.directionTag(change.trade.direction)) \(Format.volume(change.trade.volume)): \(change.isChanged ? change.words(digits: digits) : "nothing changed")")
                    .textRole(.titleS).fixedSize(horizontal: false, vertical: true)
                if let problem { ProblemLine(problem) }
                HStack(spacing: Theme.Space.s) {
                    WideButton("Put back") { feed.change = nil }.disabled(feed.sending)
                    WideButton(feed.sending ? "Sending\u{2026}" : "Apply", .main) { apply(change) }.disabled(problem != nil || !change.isChanged || feed.sending)
                }
                Text("Nothing is sent until you press Apply.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func wrong(_ c: TradeLineChange) -> String? {
        if let locked = model.tradingLocked { return locked }
        guard let live = model.state?.findTrade(ticket: c.trade.ticket, pending: c.trade.pending) else { return "This trade has closed, filled or gone. Put the lines back." }
        if live.version != c.trade.version { return "This trade changed at the broker. Put the lines back and look again." }
        let quote = model.quotes[c.trade.symbol]
        return c.problem(bid: quote?.bid ?? 0, ask: quote?.ask ?? 0)
    }

    private func apply(_ change: TradeLineChange) {
        guard let account = model.account, !feed.sending else { return }
        feed.sending = true
        feed.note = "Sending\u{2026}"
        Task {
            let result = await model.changeTrade(change.trade, change.operation, on: account)
            feed.note = result.isDone ? "Changed." : result.words
            feed.sending = false
            // A refused change stays on show; one that may be in must not be sent twice.
            if case .refused = result { return }
            if feed.change == change { feed.change = nil }
        }
    }
}

// MARK: - a study being placed

/// Moves and resizes a study without dragging, and puts it back.
struct PlaceBar: View {
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    var id: String

    private var box: ChartBox? { id == "volume" ? desk.live.volumeBox ?? ChartBox.volume : desk.live.studyBoxes[id] }
    private var name: String { id == "volume" ? "Volume" : id == DrawnStudy.scriptBox ? "Scripts" : feed.studies.first { $0.id == id }?.title ?? desk.live.settings.name(id) }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            HStack {
                Text(name).textRole(.titleS)
                Spacer()
                Button("Done") { feed.selected = nil }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
            if let box {
                Text("Drag its name to move it, an edge to resize it. \(box.words)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                HStack(spacing: Theme.Space.s) {
                    Menu {
                        ForEach(BoxStep.allCases, id: \.self) { step in
                            Button(step.rawValue) { put(box.stepped(step, plot: feed.view.plot)) }
                        }
                    } label: { Text("Move or resize").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap) }
                        .buttonStyle(.bordered)
                    WideButton(id == "volume" ? "Standard place" : "Own pane") { put(nil) }
                }
            } else {
                WideButton("Move onto the chart") { put(ChartBox.first(desk.live.studyBoxes.count)) }
            }
        }
    }

    private func put(_ box: ChartBox?) {
        desk.change { live in if id == "volume" { live.volumeBox = box } else { live.studyBoxes[id] = box } }
    }
}
