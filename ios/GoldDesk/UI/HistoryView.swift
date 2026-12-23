import DeskKit
import SwiftUI

/// Closed trades: what the period made, then the trades themselves. Everything
/// that narrows the list is behind Filter, and everything about one trade is on its page.
struct HistoryView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @AppStorage("historyPeriod") private var periodName = HistoryPeriod.today.rawValue
    @AppStorage("historyFrom") private var fromS = 0.0
    @AppStorage("historyTo") private var toS = 0.0
    @State private var filter = Filter()
    @State private var trades: [ClosedTrade] = []
    @State private var deals: [CoreDeal] = []
    @State private var entries: [JournalEntry] = []
    @State private var balances: [JournalBalance] = []
    @State private var window: (from: Int64, to: Int64) = (0, 0)
    /// The account and period `trades` are for.
    @State private var loadedFor: String?
    @State private var problem: String?
    @State private var journalProblem: String?
    @State private var everyAccount = false
    @State private var bySource = false
    @State private var pickedDay: Int64?
    @State private var reads = 0
    @State private var sheet: Showing?

    struct Filter: Equatable {
        var source = "", channel = "", market = "", tag = ""
        var count: Int { [source, channel, market, tag].filter { !$0.isEmpty }.count }
    }
    private enum Showing: Identifiable {
        case filter, dates, log, balances, sharing
        case trade(LedgerRow)
        var id: String {
            switch self {
            case .filter: return "filter"
            case .dates: return "dates"
            case .log: return "log"
            case .balances: return "balances"
            case .sharing: return "sharing"
            case let .trade(row): return row.id
            }
        }
    }

    private var period: HistoryPeriod { HistoryPeriod(rawValue: periodName) ?? .today }
    /// Only a comment naming a known channel counts as a signal.
    private var channels: [ChannelRef] { model.signals.channels.map { ChannelRef(id: $0.id, name: $0.name) } }
    /// The journal, while signed in and the brand offers it. Paper trades never go into it.
    private var hasJournal: Bool { hub.signedIn && hub.viewer.features.contains("journal") && !model.onPaper }
    private var login: Int64? { if case let .mt5(login, _)? = model.account { return login } else { return nil } }
    private var offset: Int64 { model.state?.serverUtcOffsetSeconds ?? (model.hasAccount ? 0 : Int64(TimeZone.current.secondsFromGMT())) }
    private var wanted: String { "\(periodName)|\(fromS)|\(toS)|\(model.account?.text ?? "")|\(model.connected)|\(hasJournal)|\(everyAccount)|\(reads)" }

    private var all: [LedgerRow] {
        TradeLedger.merge(trades, login: login, entries: hasJournal ? entries : [], fromMs: window.from * 1000, toMs: window.to * 1000, everyAccount: everyAccount)
    }
    private func shown(_ all: [LedgerRow]) -> [LedgerRow] {
        let known = channels
        return all.filter { r in
            (filter.source.isEmpty || TradeLedger.source(r, known) == filter.source) && (filter.channel.isEmpty || TradeLedger.channel(r, known) == filter.channel)
                && (filter.market.isEmpty || r.trade.symbol == filter.market) && (filter.tag.isEmpty || r.tags.contains { $0.lowercased() == filter.tag.lowercased() })
        }
    }
    private func currency(_ r: LedgerRow) -> String {
        if r.kind == .account || (login != nil && r.account == login) { return model.state?.currency ?? "" }
        return balances.first { $0.account == r.account }?.currency ?? ""
    }
    private func sourceName(_ r: LedgerRow) -> String { TradeLedger.channel(r, channels) ?? TradeLedger.source(r, channels) }

    var body: some View {
        let all = self.all, rows = shown(all), totals = TradeLedger.totals(rows, currency: currency)
        VStack(spacing: 0) {
            result(rows, all, totals)
            ChoiceBar(options: HistoryPeriod.allCases.map { (value: $0, label: $0.label) },
                      selection: Binding(get: { period }, set: { if $0 == .dates { sheet = .dates } else { periodName = $0.rawValue; pickedDay = nil } }))
                .padding(.horizontal, Theme.Space.l)
            viewRow(all)
            if router.historyPage == .performance {
                if totals.count > 1 {
                    EmptyCard(title: "More than one currency", message: "These trades are not added together. Show one account to see its performance.").padding(Theme.Space.l)
                    Spacer(minLength: 0)
                } else {
                    JournalAnalyticsView(trades: rows.map(\.trade), currency: totals.first?.currency ?? model.state?.currency ?? "", days: max(1, Int((window.to - window.from) / 86_400)))
                }
            } else {
                list(rows, all, totals)
            }
        }
        .background(Theme.background)
        .navigationTitle("History")
        .toolbar { ToolbarItem(placement: .primaryAction) { more(rows) } }
        .task(id: wanted) { await load() }
        .sheet(item: $sheet) { which in page(which, all) }
    }

    private func result(_ rows: [LedgerRow], _ all: [LedgerRow], _ totals: [(currency: String, net: Double)]) -> some View {
        let net = rows.reduce(0) { $0 + $1.net }, tone = totals.count > 1 ? Theme.text : Theme.tone(Tone(net))
        let share = totals.count > 1 ? nil : model.state.flatMap { s in
            TradeLedger.percent(rows, all: all, balance: s.balance, equity: s.equity, floating: s.positions.reduce(0) { $0 + $1.net }, login: login)
        }
        return VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline, spacing: Theme.Space.s) {
                Text(TradeLedger.words(totals)).textRole(.headlineS).figures().fixedSize(horizontal: false, vertical: true)
                if let share { Text("\(Format.signed(share))%").textRole(.titleM).figures() }
            }
            .foregroundStyle(tone)
            Text(TradeLedger.counts(rows)).textRole(.bodyM)
            if let s = model.state {
                Text("Balance \(Format.number(s.balance)) \(s.currency)" + (s.equity > 0 && abs(s.equity - s.balance) >= 0.01 ? ", equity \(Format.number(s.equity)) \(s.currency)" : ""))
                    .textRole(.bodyS).figures().foregroundStyle(Theme.textMuted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Theme.Space.l)
        .padding(.vertical, Theme.Space.s)
        .accessibilityElement(children: .combine)
    }

    private func viewRow(_ all: [LedgerRow]) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            HStack(spacing: Theme.Space.s) {
                ChoiceBar(options: [(value: Page.history, label: "Trades"), (value: Page.performance, label: "Performance")], selection: $router.historyPage)
                Button { sheet = .filter } label: {
                    Label(filter.count == 0 ? "Filter" : "Filter (\(filter.count))", systemImage: "line.3.horizontal.decrease").textRole(.labelL).frame(minHeight: Theme.minTap)
                }
                .buttonStyle(.borderless).fixedSize()
            }
            if period == .dates { Text(datesWords).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            if filter.count > 0 {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        if !filter.source.isEmpty { off(filter.source) { filter.source = ""; filter.channel = "" } }
                        if !filter.channel.isEmpty { off(filter.channel) { filter.channel = "" } }
                        if !filter.market.isEmpty { off(marketName(model.markets.label(filter.market))) { filter.market = "" } }
                        if !filter.tag.isEmpty { off("#\(filter.tag)") { filter.tag = "" } }
                    }
                }
            }
        }
        .padding(.horizontal, Theme.Space.l)
        .padding(.vertical, Theme.Space.s)
    }
    private func off(_ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Label(label, systemImage: "xmark").textRole(.labelL).padding(.horizontal, Theme.Space.s).frame(minHeight: Theme.minTap) }
            .buttonStyle(.bordered).accessibilityLabel("Remove the filter \(label)")
    }
    private var datesWords: String {
        let a = DayWords.shortDay(Date(timeIntervalSince1970: fromS)), b = DayWords.shortDay(Date(timeIntervalSince1970: toS))
        return a == b ? "Showing \(a)" : "Showing \(a) to \(b)"
    }

    private func more(_ rows: [LedgerRow]) -> some View {
        Menu {
            if hasJournal, login != nil { Toggle("All accounts", isOn: $everyAccount) }
            Toggle("Results by source", isOn: $bySource)
            if hasJournal {
                Button("Log a trade\u{2026}") { sheet = .log }
                Button("Starting balances\u{2026}") { sheet = .balances }
                Button("Share your journal\u{2026}") { sheet = .sharing }
            }
            if !rows.isEmpty { ShareLink("Export as CSV", item: TradeLedger.csv(rows, offsetSeconds: offset, source: sourceName)) }
        } label: { Image(systemName: "ellipsis.circle").frame(minWidth: Theme.minTap, minHeight: Theme.minTap) }
            .accessibilityLabel("More for History")
    }

    private func list(_ rows: [LedgerRow], _ all: [LedgerRow], _ totals: [(currency: String, net: Double)]) -> some View {
        let days = TradeLedger.days(rows, offsetSeconds: offset), picked = pickedDay.flatMap { p in days.contains { $0.day == p } ? p : nil }
        return List {
            Section { notes(rows, all) }.listRowSeparator(.hidden)
            if !rows.isEmpty, totals.count <= 1 {
                if period == .month { Section { MonthResults(days: days, picked: $pickedDay) }.listRowSeparator(.hidden) }
                if period == .month || bySource { Section { sources(rows, days) } }
            }
            if let picked, let day = days.first(where: { $0.day == picked }) {
                Section {
                    HStack {
                        Text("Showing \(DayWords.day(day.date, zone: gmt))").textRole(.titleS)
                        Spacer()
                        Button("Whole month") { pickedDay = nil }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
                    }
                }
            }
            ForEach(days.filter { picked == nil || $0.day == picked }) { day in
                Section {
                    ForEach(day.rows) { r in
                        Button { sheet = .trade(r) } label: {
                            HistoryRow(row: r, market: filter.market.isEmpty ? marketName(model.markets.label(r.trade.symbol)) : nil, offset: offset, source: sourceName(r)).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityHint("Opens this trade")
                    }
                } header: {
                    let sum = TradeLedger.totals(day.rows, currency: currency)
                    HStack {
                        Text(DayWords.day(day.date, zone: gmt))
                        Spacer()
                        Text(TradeLedger.words(sum)).figures().foregroundStyle(sum.count > 1 ? Theme.text : Theme.tone(Tone(day.rows.reduce(0) { $0 + $1.net })))
                    }
                    .textRole(.labelM).textCase(nil)
                }
            }
            standing(rows, totals)
        }
        .refreshable { await load() }
    }
    private var gmt: TimeZone { TimeZone(secondsFromGMT: 0) ?? .current }

    @ViewBuilder private func notes(_ rows: [LedgerRow], _ all: [LedgerRow]) -> some View {
        if let problem {
            ProblemLine(problem)
            WideButton("Try again") { reads += 1 }
        }
        if let journalProblem {
            ProblemLine("Your journal did not load. \(journalProblem)")
            WideButton("Try again") { reads += 1 }
        }
        if !hub.signedIn, !model.onPaper {
            Button("Sign in to write notes on your trades") { router.open(.profile) }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
        }
        if !model.onPaper, model.client != nil, model.signalsLoaded == false, !filter.source.isEmpty {
            ProblemLine("The channel list did not load, so signal trades show under Other until it does.")
        }
        if model.onPaper { Text("A paper account lists its last 40 trades only.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        if loadedFor != wanted {
            HStack { ProgressView(); Text("Loading closed trades. The first time can take a minute.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        } else if rows.isEmpty, problem == nil {
            EmptyCard(title: "No closed trades", message: !all.isEmpty ? "None match these filters. Remove one to see more."
                        : period == .today ? "Nothing has closed today. Choose Week or Month to look further back." : "A trade shows here once it has closed. Choose a longer time to look further back.")
        }
    }

    private func sources(_ rows: [LedgerRow], _ days: [LedgerDay]) -> some View {
        let groups = Dictionary(grouping: rows, by: sourceName).map { (name: $0.key, net: $0.value.reduce(0) { $0 + $1.net }) }.sorted { $0.net > $1.net }
        let sums = days.map { (date: $0.date, net: $0.rows.reduce(0) { $0 + $1.net }) }
        return Group {
            Text("By source").textRole(.titleS)
            ForEach(groups, id: \.name) { g in KeyValueRow(key: g.name, value: Format.money(g.net, currency: ""), valueColor: Theme.tone(Tone(g.net))) }
            if sums.count > 1, let best = sums.max(by: { $0.net < $1.net }), let worst = sums.min(by: { $0.net < $1.net }) {
                Text("Best day \(DayWords.shortDay(best.date, zone: gmt)), \(Format.signed(best.net)). Worst \(DayWords.shortDay(worst.date, zone: gmt)), \(Format.signed(worst.net)).")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    /// The period in more detail and the account now, after the trades: neither is what History is opened for.
    @ViewBuilder private func standing(_ rows: [LedgerRow], _ totals: [(currency: String, net: Double)]) -> some View {
        if !rows.isEmpty {
            Section("This period") {
                if totals.count > 1 {
                    Text("These trades are in more than one currency, so they are not added together.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                } else {
                    let won = rows.filter { $0.net > 0 }, lost = rows.filter { $0.net < 0 }, unit = totals.first?.currency ?? ""
                    let up = won.reduce(0) { $0 + $1.net }, down = lost.reduce(0) { $0 + $1.net }
                    KeyValueRow(key: "Won, \(won.count)", value: Format.money(up, currency: unit), valueColor: Theme.tone(Tone(up)))
                    KeyValueRow(key: "Lost, \(lost.count)", value: Format.money(down, currency: unit), valueColor: Theme.tone(Tone(down)))
                    KeyValueRow(key: "Average trade", value: Format.money((up + down) / Double(rows.count), currency: unit), valueColor: Theme.tone(Tone(up + down)))
                    if down < 0 { KeyValueRow(key: "Won for each 1 lost", value: Format.number(up / -down)) }
                }
            }
        }
        if let s = model.state {
            Section(model.accountName) {
                let open = s.positions.reduce(0) { $0 + $1.net }
                KeyValueRow(key: "Equity", value: "\(Format.number(s.equity)) \(s.currency)")
                KeyValueRow(key: "Margin used", value: "\(Format.number(s.margin)) \(s.currency)")
                KeyValueRow(key: "Margin free", value: "\(Format.number(s.marginFree)) \(s.currency)")
                KeyValueRow(key: "Margin level", value: s.marginLevel > 0 ? "\(Format.number(s.marginLevel, digits: 0))%" : "No open trades")
                KeyValueRow(key: "Open profit and loss", value: Format.money(open, currency: s.currency), valueColor: Theme.tone(Tone(open)))
            }
        }
    }

    @ViewBuilder private func page(_ which: Showing, _ all: [LedgerRow]) -> some View {
        Group {
            switch which {
            case .filter:
                HistoryFilterSheet(filter: $filter, rows: all, channels: channels, journal: hasJournal, count: shown(all).count)
            case .dates:
                HistoryDatesSheet(from: fromS > 0 ? Date(timeIntervalSince1970: fromS) : Date(), to: toS > 0 ? Date(timeIntervalSince1970: toS) : Date()) { a, b in
                    fromS = a.timeIntervalSince1970; toS = b.timeIntervalSince1970; periodName = HistoryPeriod.dates.rawValue; pickedDay = nil
                }
            case .log: LogTradeSheet { reads += 1 }
            case .balances: JournalBalancesSheet { reads += 1 }
            case .sharing: JournalSharingSheet()
            case let .trade(row):
                HistoryTradePage(row: row, deals: deals.filter { row.kind == .account && $0.positionId == row.trade.positionId }, offset: offset, source: sourceName(row), currency: currency(row),
                                 balanceAfter: model.state.flatMap { TradeLedger.balances(all, balance: $0.balance, login: login)[row.id] }, login: login, channels: channels,
                                 journal: hasJournal) { reads += 1 }
            }
        }
        .environmentObject(model).environmentObject(hub).environmentObject(router)
    }

    private func load() async {
        let asked = wanted, usesJournal = hasJournal, who = login, everyone = everyAccount
        // Another account's trades are never left on show.
        if loadedFor?.components(separatedBy: "|")[3] != asked.components(separatedBy: "|")[3] { trades = []; deals = []; entries = [] }
        let now = Int64(Date().timeIntervalSince1970)
        let span = period.window(now: now, offsetSeconds: offset, from: Date(timeIntervalSince1970: fromS), to: Date(timeIntervalSince1970: toS))
        window = span
        var why: String?
        if model.hasAccount {
            do {
                // A trade belongs to the day it closed, so its opening deal may be well before the period.
                let rows = try await model.deals(from: span.from - 30 * 86_400, to: span.to)
                guard asked == wanted, !Task.isCancelled else { return }
                deals = rows
                trades = aggregateTrades(rows)
            } catch {
                guard asked == wanted, !Task.isCancelled else { return }
                why = model.describe(error)
            }
        } else if !usesJournal { why = "Add an account to see its trades." }
        problem = why
        if usesJournal {
            let (found, reason) = await hubLoad(hub) { try await $0.journal(login: who, everyAccount: everyone, sinceMs: (span.from - 30 * 86_400) * 1000) }
            guard asked == wanted, !Task.isCancelled else { return }
            if let found { entries = found }
            journalProblem = reason
            // Only the names of other accounts' currencies, so a failure costs nothing but the name.
            if everyone, let kept = await hubLoad(hub, { try await $0.journalBalances() }).0 { balances = kept }
        } else { entries = []; journalProblem = nil }
        guard asked == wanted, !Task.isCancelled else { return }
        loadedFor = asked
        await model.refreshSignals()
    }
}

/// The month as a calendar, Monday first. A day with trades shows only its own when pressed.
private struct MonthResults: View {
    var days: [LedgerDay]
    @Binding var picked: Int64?

    var body: some View {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let newest = days.first?.date ?? Date()
        let first = cal.date(from: cal.dateComponents([.year, .month], from: newest)) ?? newest
        let start = Int64(first.timeIntervalSince1970) / 86_400, count = cal.range(of: .day, in: .month, for: first)?.count ?? 30, lead = (cal.component(.weekday, from: first) + 5) % 7
        let sums = Dictionary(uniqueKeysWithValues: days.map { ($0.day, $0.rows.reduce(0) { $0 + $1.net }) })
        return VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(DayWords.month(first, zone: cal.timeZone)).textRole(.titleS)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 7), spacing: 4) {
                ForEach(-7..<(lead + count), id: \.self) { n in
                    if n < 0 { Text(["M", "T", "W", "T", "F", "S", "S"][n + 7]).textRole(.labelS).foregroundStyle(Theme.textMuted) }
                    else if n < lead { Color.clear.frame(height: 40) }
                    else { cell(n - lead + 1, start + Int64(n - lead), sums) }
                }
            }
        }
    }

    @ViewBuilder private func cell(_ number: Int, _ day: Int64, _ sums: [Int64: Double]) -> some View {
        if let net = sums[day] {
            let tone = Theme.tone(Tone(net))
            Button { picked = picked == day ? nil : day } label: {
                VStack(spacing: 0) {
                    Text("\(number)").textRole(.labelM)
                    Text(net > 0 ? Tokens.Glyph.up : net < 0 ? Tokens.Glyph.down : "0").textRole(.labelS).foregroundStyle(tone)
                }
                .frame(maxWidth: .infinity, minHeight: 40)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(tone.opacity(0.2)))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(picked == day ? Theme.text : Color.clear, lineWidth: 2))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(number), \(Format.signed(net))")
            .accessibilityAddTraits(picked == day ? .isSelected : [])
        } else {
            Text("\(number)").textRole(.labelM).foregroundStyle(Theme.textMuted).frame(maxWidth: .infinity, minHeight: 40)
        }
    }
}

private struct HistoryFilterSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Binding var filter: HistoryView.Filter
    var rows: [LedgerRow]
    var channels: [ChannelRef]
    var journal: Bool
    var count: Int

    init(filter: Binding<HistoryView.Filter>, rows: [LedgerRow], channels: [ChannelRef], journal: Bool, count: Int) {
        _filter = filter; self.rows = rows; self.channels = channels; self.journal = journal; self.count = count
    }

    var body: some View {
        let signals = TradeSource.signals.rawValue
        let named = Array(Set(rows.filter { TradeLedger.source($0, channels) == signals }.compactMap { TradeLedger.channel($0, channels) })).sorted()
        let markets = Array(Set(rows.map(\.trade.symbol))).filter { !$0.isEmpty }.sorted(), tags = TradeLedger.tags(rows)
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    group("Where it came from", TradeSource.allCases.map { (value: $0.rawValue, label: $0.rawValue) } + (journal ? [(value: TradeLedger.logged, label: TradeLedger.logged)] : []), "Everywhere",
                          Binding(get: { filter.source }, set: { filter.source = $0; if $0 != signals { filter.channel = "" } }))
                    if filter.source == signals, named.count > 1 || !filter.channel.isEmpty { group("Channel", named.map { (value: $0, label: $0) }, "Every channel", $filter.channel) }
                    if markets.count > 1 || !filter.market.isEmpty { group("Market", markets.map { (value: $0, label: marketName(model.markets.label($0))) }, "Every market", $filter.market) }
                    if !tags.isEmpty || !filter.tag.isEmpty { group("Your tags", tags.map { (value: $0, label: "#\($0)") }, "Any", $filter.tag) }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .safeAreaInset(edge: .bottom) { WideButton(count == 1 ? "Show 1 trade" : "Show \(count) trades", .main) { dismiss() }.padding(Theme.Space.l).background(Theme.background) }
            .background(Theme.background)
            .navigationTitle("Filter trades")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { if filter.count > 0 { Button("Clear all") { filter = HistoryView.Filter() } } } }
        }
        .sheetRoom(width: 480, height: 560)
    }

    private func group(_ title: String, _ options: [(value: String, label: String)], _ none: String, _ picked: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Text(title).textRole(.titleS)
            Chips(options: [(value: "", label: none)] + options, picked: { $0 == picked.wrappedValue }) { picked.wrappedValue = $0 }
        }
    }
}

private struct HistoryDatesSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State var from: Date
    @State var to: Date
    var done: (Date, Date) -> Void

    init(from: Date, to: Date, done: @escaping (Date, Date) -> Void) { _from = State(initialValue: from); _to = State(initialValue: to); self.done = done }

    var body: some View {
        NavigationStack {
            Form {
                DatePicker("From", selection: $from, in: ...Date(), displayedComponents: .date)
                DatePicker("To, that day included", selection: $to, in: ...Date(), displayedComponents: .date)
            }
            .navigationTitle("Choose dates")
            .smallTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Show") { done(min(from, to), max(from, to)); dismiss() } }
            }
        }
        .sheetRoom(width: 380, height: 300)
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

/// One closed trade, always two lines: what it was and what it made, then when,
/// for how long, where it came from and how it closed.
struct HistoryRow: View {
    var row: LedgerRow
    /// Said only when the list holds more than one.
    var market: String?
    var offset: Int64
    var source: String

    var body: some View {
        let t = row.trade, held = HeldWords.between(t.openTime, t.closeTime)
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: Theme.Space.s) {
                Text([Format.directionTag(t.side), market ?? "", t.volume > 0 ? Format.volume(t.volume) : ""].filter { !$0.isEmpty }.joined(separator: " ")).textRole(.titleS).lineLimit(1)
                Spacer(minLength: 0)
                Text(Format.signed(t.net)).textRole(.titleM).figures().foregroundStyle(Theme.tone(Tone(t.net))).fixedSize()
            }
            HStack(spacing: Theme.Space.s) {
                Text([Format.brokerTime(t.closeTime, offsetSeconds: offset, pattern: "HH:mm"), held.isEmpty ? "" : "held \(held)", source].filter { !$0.isEmpty }.joined(separator: ", ")).lineLimit(1)
                Spacer(minLength: 0)
                Text(t.closeWords).fixedSize()
            }
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            // The member's own words.
            if !row.note.isEmpty { Text("\u{201C}\(row.note)\u{201D}").textRole(.bodyS).foregroundStyle(Theme.accent).lineLimit(1) }
        }
        .frame(minHeight: Theme.minTap)
        .accessibilityElement(children: .combine)
    }
}
