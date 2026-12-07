import DeskKit
import SwiftUI

/// Closed trades from the broker's own deals, grouped per position, with the
/// period's total and a filter by where each trade came from.
struct HistoryView: View {
    @EnvironmentObject private var model: AppModel
    @State private var days = 7
    @State private var source: TradeSource?
    @State private var showAnalytics = false
    @State private var trades: [ClosedTrade] = []
    @State private var loading = false
    @State private var error: String?

    /// Only a comment naming a known channel counts as a signal.
    private var channels: [ChannelRef] { model.signals.channels.map { ChannelRef(id: $0.id, name: $0.name) } }

    var body: some View {
        let channels = self.channels
        let channelsLoaded = model.signalsLoaded
        let currency = model.state?.currency ?? ""
        let shown = trades.filter { source == nil || $0.source(channels: channels) == source }
        let net = shown.reduce(0) { $0 + $1.net }
        let wins = shown.filter { $0.net > 0 }.count
        Group {
            if showAnalytics {
                VStack(spacing: 0) {
                    ChoiceBar(options: [(value: false, label: "Trades"), (value: true, label: "Performance")], selection: $showAnalytics)
                        .padding(.horizontal)
                        .padding(.top, 8)
                    JournalAnalyticsView(trades: shown, currency: currency.isEmpty ? "USD" : currency)
                }
            } else {
        List {
            Section {
                ChoiceBar(options: [(value: false, label: "Trades"), (value: true, label: "Performance")], selection: $showAnalytics)
                ChoiceBar(options: [(value: 1, label: "Today"), (value: 7, label: "7 days"), (value: 30, label: "30 days")],
                          selection: $days)
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text(source.map { "\($0.rawValue) net" } ?? "Net").textRole(.labelM).foregroundStyle(Theme.textMuted)
                    MoneyText(value: net, currency: currency, role: .display)
                }
                HStack {
                    Metric(label: "Trades", value: "\(shown.count)")
                    Metric(label: "Won", value: shown.isEmpty ? "—" : "\(wins) of \(shown.count)")
                }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        FilterChip(title: "All", selected: source == nil) { source = nil }
                        ForEach(TradeSource.allCases, id: \.self) { s in
                            FilterChip(title: s.rawValue, selected: source == s) { source = s }
                        }
                    }
                }
                if channelsLoaded == false {
                    Text("The channel list did not load, so signal trades show under Other. Pull to refresh.")
                        .textRole(.bodyS).foregroundStyle(Theme.caution)
                }
                if let error {
                    Text(error).textRole(.bodyS).foregroundStyle(Theme.caution)
                }
            }
            .listRowSeparator(.hidden)

            Section {
                if shown.isEmpty && !loading {
                    EmptyCard(title: "No closed trades",
                              message: trades.isEmpty
                                ? "A trade shows here once the broker closes it, whether it came from a signal, the chart or MT5."
                                : "No \(source?.rawValue.lowercased() ?? "") trades closed in this period. Choose All to see every trade.")
                        .listRowBackground(Color.clear)
                }
                ForEach(shown) { t in
                    HistoryRow(trade: t, spec: model.state?.specs[t.symbol], currency: currency,
                               label: model.markets.label(t.symbol), offset: model.state?.serverUtcOffsetSeconds,
                               source: t.source(channels: channels), channel: t.channel(channels)?.name)
                }
            }
        }
            }
        }
        .navigationTitle("History")
        .refreshable { await load() }
        .task(id: "\(days)|\(model.client != nil)") { await load() }
    }

    private func load() async {
        guard let client = model.client else { return }
        loading = true
        defer { loading = false }
        let now = Int64(Date().timeIntervalSince1970)
        let offset = model.state?.serverUtcOffsetSeconds ?? 0
        // "Today" is the broker's trading day, as on the desk.
        let from = days == 1 ? serverDayStart(now, offsetSeconds: offset) : now - Int64(days) * 86_400
        do {
            // Deals from before the window close positions opened inside it,
            // so fetch a month more and keep trades that closed in the window.
            let deals = try await client.deals(from: from - 30 * 86_400, to: now + 60)
            trades = aggregateTrades(deals).filter { $0.closeTime >= from }
            error = nil
        } catch {
            self.error = model.describe(error)
        }
        // The channel list decides what counts as a signal; a failure is
        // said on the page, not hidden.
        await model.refreshSignals()
    }
}

/// A filter chip: for filters only, never for a choice (docs/DESIGN.md).
struct FilterChip: View {
    var title: String
    var selected: Bool
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(selected ? "\u{2713} \(title)" : title)
                .textRole(.labelL)
                .padding(.horizontal, Theme.Space.m)
                .frame(minHeight: Theme.minTap)
                .foregroundStyle(selected ? Theme.text : Theme.textMuted)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(selected ? Theme.surfaceRaised : Color.clear))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(selected ? Theme.accent : Theme.outline))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct HistoryRow: View {
    var trade: ClosedTrade
    var spec: CoreSpec?
    var currency: String
    var label: String
    var offset: Int64?
    var source: TradeSource
    var channel: String?

    var body: some View {
        let digits = spec?.digits ?? 2
        let pips = closedPips(buy: trade.isBuy, entry: trade.entry, exit: trade.exit, spec: spec)
        let edge = Theme.tone(Tone(trade.net))
        HStack(alignment: .top, spacing: Theme.Space.m) {
            // The coloured edge repeats the result; the close reason says it in words.
            RoundedRectangle(cornerRadius: 2).fill(edge).frame(width: 4)
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                HStack(spacing: Theme.Space.s) {
                    DirectionTag(wire: trade.side)
                    Text(marketName(label)).textRole(.titleM).lineLimit(1)
                }
                Text("\(Format.volume(trade.volume)) lots · \(channel.map { "From \($0)" } ?? source.rawValue)")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                Text("\(Format.number(trade.entry, digits: digits)) → \(Format.number(trade.exit, digits: digits)) · \(trade.closeLabel)")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                Text(Format.brokerTime(trade.closeTime, offsetSeconds: offset)).textRole(.labelS).foregroundStyle(Theme.textMuted)
            }
            Spacer(minLength: Theme.Space.s)
            VStack(alignment: .trailing, spacing: Theme.Space.xs) {
                MoneyText(value: trade.net, currency: currency, role: .titleM)
                Text(pips.map(Format.pips) ?? "— pips").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
        .padding(.vertical, Theme.Space.xs)
        .accessibilityElement(children: .combine)
    }
}
