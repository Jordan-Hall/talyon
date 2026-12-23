import DeskKit
import SwiftUI

/// Open positions and pending orders as position cards: how each is doing,
/// its levels drawn to scale, what happens next, and the four things
/// you do to a moving trade, each behind a confirming sheet.
struct TradesView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var desk: ChartDesk
    @State private var pendingTab = false
    @State private var symbol = ""
    @State private var sheet: TradeSheetItem?
    @State private var confirmCloseInProfit = false
    @State private var closingInProfit = false
    @State private var closeInProfitNote: String?
    @State private var askMoveWinners = false
    /// The account that was on show when the question was asked.
    @State private var moveWinnersFor: AccountKey?
    @State private var movingWinners = false
    @State private var byItself: ByItself?
    @State private var flipping: ByItself?
    @State private var flipBusy = false
    private struct ByItself: Identifiable { var trade: ManagedTrade; var account: AccountKey; var id: String { trade.id } }

    var body: some View {
        let state = model.state
        let markets = model.markets
        let positions = state?.positions ?? []
        let orders = state?.orders ?? []
        let symbols = markets.offer(Array(Set(positions.map(\.symbol) + orders.map(\.symbol))).sorted())
        let trades = pendingTab ? orders.map { ManagedTrade(order: $0) } : positions.map { ManagedTrade(position: $0) }
        let shown = trades.filter { symbol.isEmpty || $0.symbol == symbol }
        // Channels trade the MT5 account only.
        let plans = deskPlans(model.onPaper ? SignalsState() : model.signals)
        let locked = model.tradingLocked

        ScrollView {
            LazyVStack(alignment: .leading, spacing: Theme.Space.m) {
                summary(state, positions: positions)
                let inProfit = positions.filter { $0.net > 0 }
                if !inProfit.isEmpty {
                    Button(role: .destructive) { confirmCloseInProfit = true } label: {
                        Text(closingInProfit ? "Closing…" : "Close all in profit (\(inProfit.count))…")
                            .textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.bordered)
                    .disabled(locked != nil || closingInProfit)
                    .confirmationDialog("Close all in profit (\(inProfit.count))?", isPresented: $confirmCloseInProfit, titleVisibility: .visible) {
                        Button("Close \(inProfit.count) at market", role: .destructive) { closeAllInProfit(inProfit) }
                        Button("Keep them", role: .cancel) {}
                    } message: {
                        Text("Every open position with net profit above zero closes at market.")
                    }
                }
                if !inProfit.isEmpty {
                    Button { moveWinnersFor = model.account; if desk.oneClick(model.account) { moveWinners() } else { askMoveWinners = true } } label: {
                        Text(movingWinners ? "Moving\u{2026}" : MoveWinnersWords.title + (desk.oneClick(model.account) ? "" : "\u{2026}"))
                            .textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.bordered)
                    .disabled(locked != nil || movingWinners || closingInProfit)
                    .confirmationDialog(MoveWinnersWords.ask(inProfit.count), isPresented: $askMoveWinners, titleVisibility: .visible) {
                        Button("Move the stops") { moveWinners() }
                        Button("Leave them", role: .cancel) {}
                    } message: { Text(MoveWinnersWords.about) }
                }
                if let note = closeInProfitNote {
                    Text(note).textRole(.labelM).foregroundStyle(Theme.textMuted)
                }
                if !model.onPaper { PendingBrokerRequestsView() }
                ChoiceBar(options: [(value: false, label: "Positions (\(positions.count))"),
                                    (value: true, label: "Waiting (\(orders.count))")],
                          selection: $pendingTab)
                if symbols.count > 1 || !symbol.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: Theme.Space.s) {
                            FilterChip(title: "All markets", selected: symbol.isEmpty) { symbol = "" }
                            ForEach(symbols, id: \.self) { s in
                                FilterChip(title: marketName(markets.label(s)), selected: symbol == s) { symbol = s }
                            }
                        }
                    }
                }
                if shown.isEmpty {
                    EmptyCard(title: pendingTab ? "No waiting orders" : "No open positions",
                              message: !symbol.isEmpty
                                ? "Nothing open on \(marketName(markets.label(symbol))). Choose All markets to see every trade."
                                : pendingTab
                                    ? "An order waiting to fill shows here, from a signal, the chart or MT5."
                                    : "A trade shows here the moment the broker fills it, from a signal, the chart or MT5.")
                }
                MergedTradesCard()
                if pendingTab { LinkedOrdersCard(orders: orders); OrderGuardsCard(orders: orders) }
                // Cards keep their own clock, so "price not live" appears
                // even when a frozen feed sends nothing.
                TimelineView(.periodic(from: .now, by: 5)) { context in
                    let nowMs = Int64(context.date.timeIntervalSince1970 * 1000)
                    VStack(spacing: Theme.Space.m) {
                        ForEach(shown) { t in
                            PositionCard(trade: t, spec: state?.specs[t.symbol], quote: model.quotes[t.symbol], nowMs: nowMs,
                                         currency: state?.currency ?? "", label: markets.label(t.symbol),
                                         plan: plans[t.ticket], locked: locked, paper: model.onPaper) { action in
                                if let state, let key = model.account {
                                    sheet = TradeSheetItem(trade: t, action: action, key: key, account: MobileAccount(state),
                                        receiptScope: BrokerReceiptScope.capture(brand: model.brand.id, accountMode: state.accountMode, source: hub.historySource))
                                }
                            }
                            if !t.pending {
                                WideButton(flipBusy ? "Reversing\u{2026}" : desk.oneClick(model.account) ? "Reverse" : "Reverse\u{2026}") {
                                    guard let key = model.account else { return }
                                    if desk.oneClick(key) { flip(t, key) } else { flipping = ByItself(trade: t, account: key) }
                                }
                                .disabled(locked != nil || flipBusy)
                                .accessibilityHint("Closes this trade and opens the other way")
                            }
                            if !model.onPaper, model.client != nil {
                                WideButton("What it does by itself\u{2026}") { if let key = model.account { byItself = ByItself(trade: t, account: key) } }
                            }
                        }
                    }
                }
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .navigationTitle("Trades")
        .refreshable {
            await model.refresh()
            await model.refreshSignals()
        }
        .task(id: model.client != nil) {
            // Baskets say which trade came from which signal; they change
            // less often than prices.
            while !Task.isCancelled {
                await model.refreshSignals()
                try? await Task.sleep(nanoseconds: 15_000_000_000)
            }
        }
        .confirmationDialog(flipping.map { "Reverse \(marketName(model.markets.label($0.trade.symbol)))?" } ?? "",
                            isPresented: Binding(get: { flipping != nil }, set: { if !$0 { flipping = nil } }), titleVisibility: .visible, presenting: flipping) { item in
            Button("Reverse", role: .destructive) { flip(item.trade, item.account) }
            Button("Keep it as it is", role: .cancel) {}
        } message: { item in Text(FlipWords.ask(item.trade, paper: item.account.isPaper)) }
        .sheet(item: $byItself) { item in TradeAutomationSheet(trade: item.trade, account: item.account).environmentObject(model).sheetRoom(height: 680) }
        .sheet(item: $sheet) { item in
            TradeActionSheet(item: item, spec: model.state?.specs[item.trade.symbol])
                .environmentObject(model)
                .environmentObject(hub)
                .presentationDetents([.large])
                .sheetRoom(height: 680)
        }
    }

    /// Closes each position in profit at the market, one request for each, the
    /// same way the close sheet does. It stops at one whose answer is lost.
    private func closeAllInProfit(_ picked: [CorePosition]) {
        guard !closingInProfit, let account = model.account else { return }
        closingInProfit = true
        closeInProfitNote = nil
        Task {
            var closed = 0
            var problems: [String] = []
            for p in picked {
                // It may have turned while the others were closing.
                guard let now = model.state?.positions.first(where: { $0.ticket == p.ticket }), now.net > 0 else { continue }
                let result = await model.changeTrade(ManagedTrade(position: now), .close, on: account)
                if result.isDone { closed += 1 } else { problems.append(result.words) }
                if case .unsure = result { break }
            }
            await model.refresh()
            closeInProfitNote = "Closed \(closed) of \(picked.count)." + (problems.isEmpty ? "" : " " + problems.joined(separator: " "))
            closingInProfit = false
        }
    }

    private func flip(_ trade: ManagedTrade, _ account: AccountKey) {
        guard !flipBusy else { return }
        flipBusy = true
        closeInProfitNote = nil
        Task {
            let words = await model.flip(trade, on: account).words
            closeInProfitNote = words
            Device.say(words)
            flipBusy = false
        }
    }

    private func moveWinners() {
        guard !movingWinners, let account = moveWinnersFor else { return }
        movingWinners = true
        closeInProfitNote = nil
        Task {
            closeInProfitNote = await model.moveWinners(on: account).words
            movingWinners = false
        }
    }

    @ViewBuilder private func summary(_ state: CoreState?, positions: [CorePosition]) -> some View {
        let net = positions.reduce(0) { $0 + $1.net }
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text("Open result").textRole(.labelM).foregroundStyle(Theme.textMuted)
            if let state {
                MoneyText(value: net, currency: state.currency, role: .display)
                HStack {
                    Metric(label: "Equity", value: Format.number(state.equity))
                    Metric(label: "Free margin", value: Format.number(state.marginFree))
                }
            } else {
                Text("—").textRole(.display)
            }
        }
    }
}

/// Which card action opened the sheet.
enum TradeAction: String {
    case edit, breakeven, partial, close, cancel
}

/// A trade and the action about to be confirmed, for `.sheet(item:)`.
struct TradeSheetItem: Identifiable {
    var trade: ManagedTrade
    var action: TradeAction
    /// The account the trader was looking at when the sheet opened.
    var key: AccountKey
    var account: MobileAccount
    var receiptScope: BrokerReceiptScope

    var id: String { "\(trade.id)-\(action.rawValue)" }
}

/// One open position or pending order (docs/DESIGN.md, Position card).
struct PositionCard: View {
    var trade: ManagedTrade
    var spec: CoreSpec?
    var quote: CoreTick?
    var nowMs: Int64
    var currency: String
    /// The market as the brand names it (DXY for USDX).
    var label: String
    var plan: DeskPlan?
    /// Why no action can be taken now, or nil.
    var locked: String?
    var paper = false
    var onAction: (TradeAction) -> Void

    var body: some View {
        let digits = spec?.digits ?? 2
        let pip = spec?.pipSize ?? 0
        let fresh = quote.map { TradeMath.fresh(nowMs: nowMs, quoteTimeMs: $0.timeMs, maximumAgeMs: 60_000) } ?? false
        let current: Double = {
            guard let quote else { return 0 }
            let p = trade.buy ? quote.bid : quote.ask
            return p > 0 ? p : 0
        }()
        let limits = spec?.tradeLimits
        let breakeven = limits.map {
            TradeMath.breakeven(buy: trade.buy, entry: trade.entry, currentStop: trade.sl, bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, limits: $0)
        }
        let canSplit = limits.map { (try? TradeMath.split(trade.volume, $0.minimum, $0)) != nil } ?? false
        let writable = locked == nil

        VStack(alignment: .leading, spacing: Theme.Space.m) {
            // Identity on the left, "how is it doing" on the right.
            HStack(alignment: .top, spacing: Theme.Space.m) {
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    HStack(spacing: Theme.Space.s) {
                        DirectionTag(wire: trade.direction)
                        Text(marketName(label)).textRole(.titleL).lineLimit(1)
                    }
                    Text("\(Format.volume(trade.volume)) lots · \(label) · #\(trade.ticket)")
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(1)
                }
                Spacer(minLength: 0)
                VStack(alignment: .trailing, spacing: Theme.Space.xs) {
                    if trade.pending {
                        Text(Format.price(trade.entry, digits: digits)).textRole(.headlineS)
                        Text(current > 0
                             ? "waiting · \(TradeLevels.pipText(TradeLevels.pips(buy: !trade.buy, from: trade.entry, to: current, pip: pip))) away"
                             : "waiting to fill")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    } else {
                        MoneyText(value: trade.net, currency: currency)
                        if fresh {
                            Text(TradeLevels.pipText(TradeLevels.pips(buy: trade.buy, from: trade.entry, to: current, pip: pip)))
                                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        } else {
                            HStack(spacing: Theme.Space.xs) {
                                ToneMark(tone: .caution, color: Theme.caution, size: 8)
                                Text("price not live").textRole(.bodyS).foregroundStyle(Theme.caution)
                            }
                        }
                    }
                }
            }

            if !trade.pending {
                PriceRail(buy: trade.buy, entry: trade.entry, sl: trade.sl, tp: trade.tp, current: current, targets: plan?.targets ?? [])
            }

            // Stop, entry and target: how far each is and what it is worth.
            HStack(alignment: .top, spacing: Theme.Space.m) {
                LevelCell(label: "Stop",
                          value: trade.sl > 0 ? Format.price(trade.sl, digits: digits) : "None",
                          detail: trade.sl > 0 ? stopDetail(pip: pip) : "none set")
                LevelCell(label: "Entry", value: Format.price(trade.entry, digits: digits),
                          detail: current > 0 ? "now \(Format.price(current, digits: digits))" : "")
                LevelCell(label: "Target",
                          value: trade.tp > 0 ? Format.price(trade.tp, digits: digits) : "None",
                          detail: trade.tp > 0 ? TradeLevels.pipText(TradeLevels.pips(buy: trade.buy, from: trade.entry, to: trade.tp, pip: pip)) : "none set",
                          trailing: true)
            }

            DeskLine(lines: deskLines(trade, plan: plan, current: current, pip: pip, digits: digits, paper: paper))

            if trade.pending {
                actionRow([
                    CardActionSpec(label: "Edit order", action: .edit, enabled: writable && trade.editablePending),
                    CardActionSpec(label: "Cancel order…", action: .cancel, enabled: writable, destructive: true),
                ])
                if let locked {
                    reason(locked)
                } else if !trade.editablePending {
                    reason("This order has a stop-limit or an expiry. Change it in MT5 so neither is lost.")
                }
            } else {
                actionRow([
                    CardActionSpec(label: "Stop, target", action: .edit, enabled: writable),
                    CardActionSpec(label: "Breakeven", action: .breakeven, enabled: writable && fresh && breakeven?.available == true),
                    CardActionSpec(label: "Partial", action: .partial, enabled: writable && canSplit),
                    CardActionSpec(label: "Close…", action: .close, enabled: writable, destructive: true),
                ])
                if let locked {
                    reason(locked)
                } else if !fresh {
                    reason("Breakeven waits for a live price.")
                } else if breakeven?.available != true {
                    reason("Breakeven: \(breakeven?.explanation ?? "the broker's details have not loaded yet").")
                } else if !canSplit {
                    reason("Partial: both parts must meet the broker's smallest lot size.")
                }
            }
        }
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }

    /// "−60.0 pips · ▼ −17.76" for the stop.
    private func stopDetail(pip: Double) -> String {
        let pips = TradeLevels.pipText(TradeLevels.pips(buy: trade.buy, from: trade.entry, to: trade.sl, pip: pip))
        guard let cash = TradeLevels.cashAt(buy: trade.buy, entry: trade.entry, level: trade.sl, volume: trade.volume, spec: spec) else { return pips }
        return "\(pips) · \(Format.money(cash, currency: ""))"
    }

    private func reason(_ text: String) -> some View {
        Text(text).textRole(.bodyS).foregroundStyle(Theme.textMuted)
    }

    /// Four actions in a row, or two by two when the text is large.
    private func actionRow(_ specs: [CardActionSpec]) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Theme.Space.s) {
                ForEach(specs) { cardButton($0) }
            }
            VStack(spacing: Theme.Space.s) {
                ForEach(Array(stride(from: 0, to: specs.count, by: 2)), id: \.self) { i in
                    HStack(spacing: Theme.Space.s) {
                        cardButton(specs[i])
                        if i + 1 < specs.count { cardButton(specs[i + 1]) }
                    }
                }
            }
        }
    }

    private func cardButton(_ spec: CardActionSpec) -> some View {
        Button { onAction(spec.action) } label: {
            Text(spec.label).textRole(.labelL).lineLimit(1).fixedSize()
                .padding(.horizontal, Theme.Space.s)
                .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                .contentShape(Rectangle())
        }
        .buttonStyle(CardButtonStyle(destructive: spec.destructive))
        .disabled(!spec.enabled)
    }
}

struct CardActionSpec: Identifiable {
    var label: String
    var action: TradeAction
    var enabled: Bool
    var destructive = false
    var id: String { action.rawValue }
}

/// A card action: tonal, or outlined in the loss colour when it closes or cancels.
struct CardButtonStyle: ButtonStyle {
    var destructive: Bool
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(destructive ? Theme.down : Theme.text)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(destructive ? Color.clear : Theme.surfaceRaised))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(destructive ? Theme.down : Theme.outline))
            .opacity(isEnabled ? (configuration.isPressed ? 0.7 : 1) : 0.4)
    }
}

/// Stop, Entry or Target, with how far it is.
struct LevelCell: View {
    var label: String
    var value: String
    var detail: String
    var trailing = false

    var body: some View {
        VStack(alignment: trailing ? .trailing : .leading, spacing: 2) {
            Text(label).textRole(.labelM).foregroundStyle(Theme.textMuted)
            Text(value).textRole(.titleM).foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.8)
            if !detail.isEmpty {
                Text(detail).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    .multilineTextAlignment(trailing ? .trailing : .leading)
            }
        }
        .frame(maxWidth: .infinity, alignment: trailing ? .trailing : .leading)
        .accessibilityElement(children: .combine)
    }
}

/// Where the trade came from and what happens next.
struct DeskLine: View {
    var lines: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(lines.enumerated()), id: \.offset) { i, line in
                Text(line).textRole(i == 0 ? .labelL : .bodyS).foregroundStyle(i == 0 ? Theme.text : Theme.textMuted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Theme.Space.m)
        .padding(.vertical, Theme.Space.s)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.surfaceRaised))
    }
}

/// The trade drawn to scale: stop a square, entry a bar, price now a dot and
/// targets triangles. The stretch from entry to price is shaded in the profit
/// or loss colour. A sell is mirrored, so the target is always on the right.
struct PriceRail: View {
    var buy: Bool
    var entry: Double
    var sl: Double
    var tp: Double
    var current: Double
    var targets: [Double]

    var body: some View {
        let shownTargets = targets.filter { $0 > 0 }.isEmpty ? (tp > 0 ? [tp] : []) : targets.filter { $0 > 0 }
        let levels = ([entry, sl, tp, current] + shownTargets).filter { $0 > 0 }
        let lo = levels.min() ?? 0
        let hi = levels.max() ?? 0
        if levels.count >= 2 && hi > lo {
            let winning = current > 0 && (current - entry) * (buy ? 1 : -1) >= 0
            Canvas { ctx, size in
                let pad: CGFloat = 10
                let width = size.width - 2 * pad
                let y = size.height / 2
                let r: CGFloat = 5
                func x(_ price: Double) -> CGFloat {
                    let f = CGFloat((price - lo) / (hi - lo))
                    return pad + (buy ? f : 1 - f) * width
                }
                var base = Path()
                base.move(to: CGPoint(x: pad, y: y))
                base.addLine(to: CGPoint(x: size.width - pad, y: y))
                ctx.stroke(base, with: .color(Theme.outline), lineWidth: 2)
                if current > 0 {
                    var run = Path()
                    run.move(to: CGPoint(x: x(entry), y: y))
                    run.addLine(to: CGPoint(x: x(current), y: y))
                    ctx.stroke(run, with: .color((winning ? Theme.up : Theme.down).opacity(0.85)), lineWidth: 6)
                }
                if sl > 0 {
                    ctx.fill(Path(CGRect(x: x(sl) - r, y: y - r, width: 2 * r, height: 2 * r)), with: .color(Theme.down))
                }
                for t in shownTargets {
                    let cx = x(t)
                    let s = r * 1.2
                    var tri = Path()
                    tri.move(to: CGPoint(x: cx, y: y - s))
                    tri.addLine(to: CGPoint(x: cx + s, y: y + s))
                    tri.addLine(to: CGPoint(x: cx - s, y: y + s))
                    tri.closeSubpath()
                    ctx.fill(tri, with: .color(Theme.up))
                }
                var bar = Path()
                bar.move(to: CGPoint(x: x(entry), y: y - 2 * r))
                bar.addLine(to: CGPoint(x: x(entry), y: y + 2 * r))
                ctx.stroke(bar, with: .color(Theme.text), lineWidth: 2)
                if current > 0 {
                    let halo = r + 1.5
                    ctx.fill(Path(ellipseIn: CGRect(x: x(current) - halo, y: y - halo, width: 2 * halo, height: 2 * halo)), with: .color(Theme.text))
                    ctx.fill(Path(ellipseIn: CGRect(x: x(current) - r, y: y - r, width: 2 * r, height: 2 * r)),
                             with: .color(winning ? Theme.up : Theme.down))
                }
            }
            .frame(height: 26)
            .accessibilityElement()
            .accessibilityLabel("Price between stop and target")
            .accessibilityValue(winning ? "Price is on the target side of entry" : "Price is on the stop side of entry")
        }
    }
}
