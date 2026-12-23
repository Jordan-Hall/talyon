import DeskKit
import SwiftUI

/// Today on one screen: the account, what is open, what needs attention, and
/// what is coming.
struct HomeView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var closedToday: Double?
    @State private var news: [NewsCalendar.Row] = []

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if model.hasAccount { account } else { welcome }
                attention
                ArmedElsewhereCard()
                if model.hasAccount { open }
                waiting
                if !setUp.isEmpty { finish }
                coming
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .navigationTitle("Home")
        .refreshable { await model.refresh(); await load() }
        .task(id: "\(model.account?.text ?? "")|\(model.connected)|\(hub.signedIn)") {
            // Never another account's figure.
            closedToday = nil
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: 120_000_000_000)
            }
        }
    }

    // MARK: - the account

    private var welcome: some View {
        Card("Welcome. Add an account to begin.", note: "Use your own MT5 account, or practise on a paper one with pretend money at live prices.") {
            WideButton("Add an account", .main) { router.open(.accounts) }
        }
    }

    private var account: some View {
        Card {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.accountName).textRole(.titleM)
                    Text(kind).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                Spacer()
                Button("Switch…") { router.open(.accounts) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
            if let s = model.state {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Account value").textRole(.labelM).foregroundStyle(Theme.textMuted)
                    Text("\(Format.number(s.equity)) \(s.currency)").textRole(.display).lineLimit(1).minimumScaleFactor(0.6)
                }
                .accessibilityElement(children: .combine)
                HStack(alignment: .top) {
                    amount("Today", today(s), s.currency)
                    amount("Open now", s.positions.reduce(0) { $0 + $1.net }, s.currency)
                }
                HStack(alignment: .top) {
                    Metric(label: "Balance", value: Format.number(s.balance))
                    Metric(label: "Free margin", value: Format.number(s.marginFree))
                }
                if let target = s.dailyTarget {
                    Text("Daily target: \(Format.signed(target.gainPct))% of \(Format.number(target.targetPct))%\(target.hit ? ", reached" : "")")
                        .textRole(.bodyM).foregroundStyle(Theme.textMuted)
                }
            } else {
                HStack(spacing: Theme.Space.s) {
                    if model.connecting { ProgressView() }
                    Text(model.connecting ? "Connecting…" : model.lastError ?? model.paperError ?? "No account data yet.").textRole(.bodyM)
                }
            }
        }
    }

    private var kind: String {
        if model.onPaper { return "Paper \u{00B7} pretend money" }
        guard let s = model.state else { return "MT5" }
        let armed = s.engine.armed ? "\u{25CF} Armed" : "\u{25CB} Disarmed"
        return "\(s.server) \u{00B7} \(EngineText.accountKind(s)) \u{00B7} \(armed)"
    }

    private func amount(_ label: String, _ value: Double?, _ currency: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).textRole(.labelM).foregroundStyle(Theme.textMuted)
            if let value { MoneyText(value: value, currency: currency, role: .titleL) } else { Text("—").textRole(.titleL) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// Closed today plus what is open. On paper the server knows where the day started.
    private func today(_ s: CoreState) -> Double? {
        if let p = model.paperAccount, model.onPaper { return p.dayStartEquity > 0 ? p.equity - p.dayStartEquity : nil }
        return closedToday.map { $0 + s.positions.reduce(0) { $0 + $1.net } }
    }

    // MARK: - what needs attention

    private var attention: some View {
        // Its own clock: a price goes stale without anything arriving.
        TimelineView(.periodic(from: .now, by: 5)) { context in
            let issues = AccountIssues.now(model, at: context.date).filter { $0.tone != .ok }
            Card("Needs attention") {
                if issues.isEmpty && model.paperNote == nil && model.deskNote == nil {
                    HStack(spacing: Theme.Space.s) {
                        Image(systemName: "checkmark").foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                        Text("Nothing right now").textRole(.bodyM)
                    }
                    .frame(minHeight: Theme.minTap)
                }
                if let note = model.deskNote {
                    ProblemLine(note)
                    Button("Got it") { model.deskNote = nil }.frame(minHeight: Theme.minTap)
                }
                if let note = model.paperNote {
                    ProblemLine(note)
                    Button("Got it") { model.paperNote = nil }.frame(minHeight: Theme.minTap)
                }
                ForEach(Array(issues.enumerated()), id: \.offset) { _, issue in
                    Button { router.open(issue.opensAccounts ? .accounts : .trades) } label: {
                        HStack(alignment: .top, spacing: Theme.Space.s) {
                            ToneMark(tone: issue.tone, color: issue.tone == .caution ? Theme.caution : Theme.statusBackground(issue.tone), size: 12)
                                .padding(.top, Theme.Space.xs)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(issue.title).textRole(.titleS).foregroundStyle(Theme.text)
                                Text(issue.detail).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer(minLength: 0)
                        }
                        .frame(minHeight: Theme.minTap)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    // MARK: - what is open

    private var open: some View {
        let positions = model.state?.positions ?? []
        let orders = model.state?.orders ?? []
        return Card("Open trades") {
            if positions.isEmpty { Text("No open trades").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(positions.prefix(5)) { p in
                Button { router.open(market: model.markets.label(p.symbol)) } label: {
                    HStack(spacing: Theme.Space.s) {
                        DirectionTag(wire: p.side)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(marketName(model.markets.label(p.symbol))).textRole(.titleS).foregroundStyle(Theme.text)
                            Text("\(Format.volume(p.volume)) lots\(p.sl > 0 ? "" : " \u{00B7} no stop")").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        }
                        Spacer(minLength: 0)
                        MoneyText(value: p.net, currency: "", role: .titleM)
                    }
                    .frame(minHeight: Theme.minTap)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Opens it on the chart")
            }
            if !positions.isEmpty || !orders.isEmpty {
                let more = [positions.count > 5 ? "\(positions.count - 5) more open" : nil,
                            orders.isEmpty ? nil : "\(orders.count) waiting to fill"].compactMap { $0 }.joined(separator: ", ")
                WideButton(more.isEmpty ? "All trades" : "All trades: \(more)") { router.open(.trades) }
            }
        }
    }

    @ViewBuilder private var waiting: some View {
        let count = model.signals.pending.count
        // Signals come from the MT5 account, whichever account is in use.
        if count > 0, model.client != nil {
            Card("Signals") {
                Text("\(count) signal\(count == 1 ? " is" : "s are") waiting for your answer\(model.onPaper ? " on your MT5 account" : "").").textRole(.bodyM)
                WideButton("Open signals", .main) { router.open(.signals) }
            }
        }
    }

    // MARK: - setting up

    private var setUp: [(title: String, page: Page)] {
        var out: [(title: String, page: Page)] = []
        if hub.enabled && !hub.signedIn { out.append(("Sign in to \(hub.brandName)", .profile)) }
        if !model.hasMt5 && !model.onPaper { out.append(("Add an MT5 or paper account", .accounts)) }
        if model.hasAccount, !model.onPaper, let book = model.rulebook, book.rules.isEmpty { out.append(("Set your own rules, if you want any", .rules)) }
        return out
    }
    private var finish: some View {
        Card("Finish setting up") {
            ForEach(setUp, id: \.title) { step in
                Button { router.open(step.page) } label: {
                    HStack {
                        Text("\u{25CB} \(step.title)").textRole(.bodyL).foregroundStyle(Theme.text)
                        Spacer()
                        Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                    }
                    .frame(minHeight: Theme.minTap)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
    }

    // MARK: - coming up

    @ViewBuilder private var coming: some View {
        if !news.isEmpty {
            Card("Next releases") {
                ForEach(news) { CalendarRow(row: $0) }
                WideButton("Calendar and news") { router.open(.calendar) }
            }
        }
    }

    private func load() async {
        let now = Int64(Date().timeIntervalSince1970)
        if model.connected, !model.onPaper {
            let start = serverDayStart(now, offsetSeconds: model.state?.serverUtcOffsetSeconds ?? 0)
            if let deals = try? await model.deals(from: start, to: now + 60) { closedToday = deals.filter { !$0.symbol.isEmpty }.reduce(0) { $0 + $1.net } }
        }
        if let calendar = try? await model.readCalendar() {
            news = Array(calendar.rows.filter { $0.event.time > Double(now) && $0.event.isHigh }.prefix(3))
        }
    }
}

/// One release: when, how big, and its figures.
struct CalendarRow: View {
    var row: NewsCalendar.Row

    var body: some View {
        let figures = [row.actual.isEmpty ? nil : "Actual \(row.actual)", row.forecast.isEmpty ? nil : "forecast \(row.forecast)",
                       row.previous.isEmpty ? nil : "last \(row.previous)"].compactMap { $0 }.joined(separator: ", ")
        HStack(alignment: .top, spacing: Theme.Space.m) {
            Text(Date(timeIntervalSince1970: row.event.time), format: .dateTime.weekday(.abbreviated).hour().minute())
                .textRole(.labelM).foregroundStyle(Theme.textMuted).frame(minWidth: 76, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                Text("\(row.event.currency) \(row.event.title)").textRole(.titleS)
                Text("\(row.event.isHigh ? "\u{25B2} High importance" : "\(row.event.importance.capitalized) importance")\(figures.isEmpty ? "" : ". \(figures)")")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
        .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// Every release the calendar has, with a switch for the big ones only.
struct CalendarView: View {
    @EnvironmentObject private var model: AppModel
    @State private var calendar: NewsCalendar?
    @State private var problem: String?
    @State private var big = true

    var body: some View {
        let rows = (calendar?.rows ?? []).filter { !big || $0.event.isHigh }
        List {
            Section {
                ChoiceBar(options: [(value: true, label: "High only"), (value: false, label: "All releases")], selection: $big)
                if let text = problem ?? calendar?.problem { ProblemLine(text) }
                if let note = calendar?.note, !note.isEmpty { Text(note).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            }
            .listRowSeparator(.hidden)
            Section {
                if calendar == nil && problem == nil { ProgressView() }
                if calendar != nil && rows.isEmpty {
                    EmptyCard(title: "Nothing listed", message: big ? "Choose All releases to see the smaller ones." : "The calendar has no releases to show.")
                }
                ForEach(rows) { CalendarRow(row: $0) }
            } footer: { Text("Times are \(DeviceWords.this)\u{2019}s own.") }
        }
        .refreshable { await load() }
        .task { await load() }
    }

    private func load() async {
        do { calendar = try await model.readCalendar(); problem = nil } catch { problem = model.describe(error) }
    }
}
