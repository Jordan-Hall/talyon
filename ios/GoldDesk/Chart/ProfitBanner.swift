import DeskKit
import SwiftUI

/// One line over the chart when an open trade has something against it: big
/// news minutes away, or the market turning. It offers a tighter stop and
/// closing half, and asks before either unless 1-click is on.
struct ProfitBanner: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    @State private var turns: MarketTurns?
    @State private var news: [NewsCalendar.Row] = []
    @State private var now = Date().timeIntervalSince1970
    @State private var hidden: Set<String> = []
    @State private var asking: Ask?
    @State private var busy = false

    private struct Ask: Identifiable {
        var id: String { "\(warning.id)|\(half)" }
        var warning: ProfitWarning
        var trade: ManagedTrade
        var half: Bool
        var account: AccountKey
    }

    private var symbol: String { feed.key?.symbol ?? "" }
    private var spec: CoreSpec? { model.state?.specs[symbol] }
    private var positions: [CorePosition] { (model.state?.positions ?? []).filter { $0.symbol == symbol } }

    private var warning: ProfitWarning? {
        guard let spec, let quote = model.quotes[symbol], !positions.isEmpty else { return nil }
        return ProfitWarning.find(positions, turns: turns, news: news, spec: spec, bid: quote.bid, ask: quote.ask, now: now).first { !hidden.contains($0.id) }
    }

    var body: some View {
        Group {
            if feed.replay == nil, feed.draft == nil, feed.placing == nil, let warning, let trade = positions.first(where: { $0.ticket == warning.ticket }).map({ ManagedTrade(position: $0) }) {
                banner(warning, trade)
            }
        }
        .task(id: "\(feed.key?.account ?? "")|\(symbol)|\(feed.key?.timeframe ?? "")|\(positions.map(\.ticket))") { await watch() }
        .confirmationDialog(asking.map { $0.half ? "Close half?" : "Move the stop?" } ?? "",
                            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking) { ask in
            Button(ask.half ? "Close \(Format.volume(ask.warning.half ?? 0)) lots" : "Move the stop to \(price(ask.warning.stop ?? 0))") { run(ask) }
            Button("Leave it", role: .cancel) {}
        } message: { ask in
            Text("\(Format.direction(ask.trade.direction)) \(Format.volume(ask.trade.volume)) \(marketName(model.markets.label(ask.trade.symbol))) on \(model.accountName).")
        }
    }

    private func banner(_ w: ProfitWarning, _ trade: ManagedTrade) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            HStack(alignment: .top, spacing: Theme.Space.s) {
                ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, 14)
                VStack(alignment: .leading, spacing: 2) {
                    Text(w.title).textRole(.titleS)
                    Text(w.detail).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                .padding(.top, Theme.Space.s)
                Spacer(minLength: 0)
                Button("Hide") { hidden.insert(w.id) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
            if model.tradingLocked == nil, w.stop != nil || w.half != nil {
                HStack(spacing: Theme.Space.s) {
                    if let stop = w.stop { WideButton("Stop to \(price(stop))\u{2026}") { ask(w, trade, half: false) } }
                    if let half = w.half { WideButton("Close \(Format.volume(half))\u{2026}") { ask(w, trade, half: true) } }
                }
                .disabled(busy)
            }
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.bottom, Theme.Space.s)
        .background(Theme.surface)
        .overlay(alignment: .bottom) { Theme.outline.frame(height: 1) }
    }

    private func price(_ value: Double) -> String { Format.price(value, digits: spec?.digits ?? 2) }

    private func ask(_ w: ProfitWarning, _ trade: ManagedTrade, half: Bool) {
        guard let account = model.account else { return }
        let next = Ask(warning: w, trade: trade, half: half, account: account)
        if desk.oneClick(account) { run(next) } else { asking = next }
    }

    private func run(_ ask: Ask) {
        guard !busy else { return }
        let operation: TradeOperation
        if ask.half {
            guard let half = ask.warning.half else { return }
            operation = .partial(volume: half)
        } else {
            guard let stop = ask.warning.stop else { return }
            operation = .edit(sl: stop, tp: ask.trade.tp, entry: nil)
        }
        busy = true
        Task {
            let result = await model.changeTrade(ask.trade, operation, on: ask.account)
            if result.isDone {
                hidden.insert(ask.warning.id)
                feed.note = ask.half ? "Closed \(Format.volume(ask.warning.half ?? 0)) lots." : "The stop is at \(price(ask.warning.stop ?? 0))."
                await model.refresh()
            } else { feed.note = result.words }
            busy = false
        }
    }

    /// Looks only while a trade is open on this market.
    private func watch() async {
        turns = nil
        guard !positions.isEmpty, !symbol.isEmpty else { return }
        let timeframe = feed.key?.timeframe ?? "M15"
        var round = 0
        while !Task.isCancelled {
            now = Date().timeIntervalSince1970
            if round % 20 == 0, let read = try? await model.readCalendar(), read.problem == nil { news = read.rows }
            // Only an MT5 account's engine knows where the market turned.
            if round % 4 == 0, !model.onPaper, let client = model.client, let data = try? await client.chartAnalysis(symbol: symbol, timeframe: timeframe) {
                turns = (try? MarketTurns.parse(data)) ?? turns
            }
            round += 1
            try? await Task.sleep(nanoseconds: 15_000_000_000)
        }
    }
}
