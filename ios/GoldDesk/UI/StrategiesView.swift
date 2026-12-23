import DeskKit
import SwiftUI
import UniformTypeIdentifiers

/// Strategies: yours, the ready-made ones, and the finder. One "Build a
/// strategy" starts a new one, whichever way.
struct StrategiesView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @StateObject private var desk = StrategyDesk()
    @State private var tab = Tab.mine
    @State private var opened: Opened?
    @State private var building: Building?
    @State private var turningOn: LabRow?
    @State private var removing: LabRow?

    private enum Tab: String, CaseIterable { case mine = "Mine", ready = "Ready-made", finder = "AI finder" }
    enum Opened: Hashable { case strategy(String), library(String), markets, replay }
    struct Building: Identifiable {
        var id = UUID()
        var strategy: JSONDoc
        var isNew: Bool
    }

    private var armed: Bool { model.state?.engine.armed ?? false }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                ChoiceBar(options: Tab.allCases.map { (value: $0, label: $0.rawValue) }, selection: $tab)
                if let problem = desk.problem { ProblemLine(problem) }
                if let note = desk.note { NoteRow(text: note) { desk.note = nil } }
                if model.client == nil {
                    EmptyCard(title: "Connect an MT5 account first", message: "Strategies run on an MT5 account\u{2019}s own engine. A paper account does not have one.")
                    WideButton("Open accounts", .main) { router.open(.accounts) }
                } else {
                    switch tab {
                    case .mine: mine
                    case .ready: ReadyMadeView(desk: desk, open: { opened = .library($0) }, tune: { building = Building(strategy: $0, isNew: true) })
                    case .finder: FinderView(desk: desk, tune: { building = Building(strategy: $0, isNew: true) })
                    }
                }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hidesKeyboardOnScroll()
        .background(Theme.background)
        .refreshable { await desk.load(model) }
        .task(id: model.account?.text ?? "") { await desk.load(model) }
        .navigationDestination(item: $opened) { page in
            Group {
                switch page {
                case let .strategy(id): StrategyPage(desk: desk, id: id, edit: { building = Building(strategy: $0, isNew: false) })
                case let .library(id): LibraryPage(desk: desk, id: id, tune: { building = Building(strategy: $0, isNew: true) })
                case .markets: WatchedMarketsView(desk: desk)
                case .replay: PortfolioReplayView()
                }
            }
            .smallTitle()
        }
        .sheet(item: $building) { item in
            BuilderView(desk: desk, start: item.strategy, isNew: item.isNew) { id in tab = .mine; if item.isNew { opened = .strategy(id) } }
                .sheetRoom(width: 640, height: 720)
        }
        .turningOn($turningOn, armed: armed) { row in Task { await desk.setMode(model, row, .auto) } }
        .confirmationDialog(removing.map { "Delete \($0.name)?" } ?? "", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { row in
            Button("Delete strategy", role: .destructive) { remove(row) }
        } message: { Text(StrategyLab.removeWords($0.name)) }
    }

    private func build() { building = Building(strategy: StrategyBuilder.fresh(id: StrategyLab.newId(), markets: Array(desk.watched.prefix(1))), isNew: true) }
    private func remove(_ row: LabRow) { Task { await desk.write(model, done: "\(row.name) deleted.") { StrategyLab.removing(row.id, from: $0) } } }

    @ViewBuilder private var mine: some View {
        if desk.settings == nil {
            if desk.problem == nil { ProgressView("Reading your strategies\u{2026}") }
        } else {
            WideButton("Build a strategy", .main, action: build)
            if !armed { ProblemLine("The account is disarmed. Strategies on Alert still tell you; those on Auto wait until you arm it.") }
            if desk.rows.isEmpty { EmptyCard(title: "No strategies yet", message: "Build one, or start from a ready-made one that has been tested.") }
            if model.onPaper { Text("Strategies trade your MT5 account, not the paper account you are using now.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            StrategyWatchCard()
            ForEach(desk.rows) { row in card(row).padding(.leading, row.copy ? Theme.Space.xl : 0) }
            Card("Tools") {
                link("Watched markets", desk.watched.isEmpty ? "None yet" : desk.watched.joined(separator: ", ")) { opened = .markets }
                link("Portfolio replay", "Compare strategies on a research file, with costs") { opened = .replay }
                link("Pine Studio", "Write and test a script") { router.open(.pine) }
                link("Marketplace", "Scripts other people share") { router.open(.marketplace) }
            }
        }
    }

    private func link(_ title: String, _ summary: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack { SettingsLinkLabel(title: title, summary: summary); Spacer(); Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true) }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func card(_ row: LabRow) -> some View {
        let status = StrategyLab.status(row, armed: armed), results = StrategyLab.results(row, currency: model.state?.currency ?? "")
        return Card {
            Button { opened = .strategy(row.id) } label: {
                HStack(alignment: .top) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(row.name).textRole(.titleM).foregroundStyle(Theme.text)
                        Text(StrategyBuilder.summary(row.strategy)[0]).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        Text(status.text).textRole(.labelL).foregroundStyle(status.caution ? Theme.caution : Theme.text)
                        if !results.isEmpty { Text(results).textRole(.bodyS).foregroundStyle(Theme.text) }
                    }
                    Spacer()
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            ModeBar(mode: row.mode, enabled: !desk.busy) { choose(row, $0) }
            HStack(spacing: Theme.Space.s) {
                WideButton("Edit") { building = Building(strategy: row.strategy, isNew: false) }
                WideButton("Copy") { let copy = StrategyLab.duplicate(row.strategy); Task { await desk.save(model, [copy], done: "\(RawJSON.text(copy["name"]) ?? "The copy") saved, switched off.") } }
                WideButton("Delete", .danger) { removing = row }
            }
            .disabled(desk.busy)
        }
    }

    private func choose(_ row: LabRow, _ mode: RunMode) {
        guard mode != row.mode else { return }
        if mode == .auto { turningOn = row } else { Task { await desk.setMode(model, row, mode) } }
    }
}

/// Auto, Alert or Off.
struct ModeBar: View {
    var mode: RunMode
    var enabled: Bool
    var choose: (RunMode) -> Void
    var body: some View {
        ChoiceBar(options: RunMode.allCases.map { (value: $0, label: $0.label) }, selection: Binding(get: { mode }, set: choose), enabled: enabled)
    }
}

extension View {
    /// Only Auto places real trades by itself, so only Auto asks.
    func turningOn(_ row: Binding<LabRow?>, armed: Bool, confirm: @escaping (LabRow) -> Void) -> some View {
        confirmationDialog(row.wrappedValue.map { "\($0.name) on Auto?" } ?? "", isPresented: Binding(get: { row.wrappedValue != nil }, set: { if !$0 { row.wrappedValue = nil } }),
                           titleVisibility: .visible, presenting: row.wrappedValue) { r in
            Button("Turn on Auto") { confirm(r) }
            Button("Cancel", role: .cancel) {}
        } message: { Text(StrategyLab.turnOnWords($0, armed: armed)) }
    }
}

// MARK: - one strategy

struct StrategyPage: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var desk: StrategyDesk
    var id: String
    var edit: (JSONDoc) -> Void
    @State private var turningOn: LabRow?
    @State private var removing = false
    @State private var splitting = false
    @State private var working: String?
    @State private var problem: String?
    @State private var group: JSONDoc?
    @State private var walk: JSONDoc?
    @State private var notes: [String] = []

    private var currency: String { model.state?.currency ?? "" }
    private var armed: Bool { model.state?.engine.armed ?? false }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if let row = desk.row(id) { page(row) } else { EmptyCard(title: "This strategy is no longer on the account", message: "It may have been deleted on another device.") }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.background)
        .navigationTitle(desk.name(id))
        .turningOn($turningOn, armed: armed) { row in Task { await desk.setMode(model, row, .auto) } }
        .confirmationDialog("Delete \(desk.name(id))?", isPresented: $removing, titleVisibility: .visible) {
            Button("Delete strategy", role: .destructive) {
                let name = desk.name(id)
                Task { if await desk.write(model, done: "\(name) deleted.", { StrategyLab.removing(id, from: $0) }) { dismiss() } }
            }
        } message: { Text(StrategyLab.removeWords(desk.name(id))) }
        .confirmationDialog("Split by session?", isPresented: $splitting, titleVisibility: .visible) {
            Button("Split into session copies") { split() }
            Button("Keep it as it is", role: .cancel) {}
        } message: { Text("Makes one copy for each session this strategy trades in. Each copy starts off, and you can change its hours, stop, target and risk.") }
    }

    @ViewBuilder private func page(_ row: LabRow) -> some View {
        let status = StrategyLab.status(row, armed: armed), all = desk.rows.map(\.strategy)
        if let problem = problem ?? desk.problem { ProblemLine(problem) }
        if let note = desk.note { NoteRow(text: note) { desk.note = nil } }
        Card {
            Text(status.text).textRole(.titleM).foregroundStyle(status.caution ? Theme.caution : Theme.text)
            ModeBar(mode: row.mode, enabled: !desk.busy) { mode in
                if mode == .auto { if row.mode != .auto { turningOn = row } } else { Task { await desk.setMode(model, row, mode) } }
            }
            Text("\(row.mode.sentence) It runs on \(model.mode == .desk ? "your computer" : DeviceWords.this).").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            ForEach(StrategyLab.notes(row), id: \.self) { ProblemLine($0) }
        }
        Card("How it is doing") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), alignment: .leading)], alignment: .leading, spacing: Theme.Space.m) {
                Metric(label: "Open now", value: money(row, "floating", when: number(row, "open") > 0), tone: Tone(number(row, "floating")))
                Metric(label: "Closed today", value: money(row, "realised_today"), tone: Tone(number(row, "realised_today")))
                Metric(label: "Closed, 30 days", value: money(row, "realised"), tone: Tone(number(row, "realised")))
                Metric(label: "Won, 30 days", value: StrategyLab.record(row))
            }
        }
        Card("What it does") {
            ForEach(Array(StrategyBuilder.summary(row.strategy).enumerated()), id: \.offset) { _, line in Text(line).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
            WideButton("Edit", .main) { edit(row.strategy) }.disabled(desk.busy)
        }
        TestCard(strategy: row.strategy, saved: true, names: { desk.name($0) }) { mask in
            let copy = StrategyLab.hoursCopy(row.strategy, mask)
            Task { await desk.save(model, [copy], done: "Added a copy that trades only these hours. It is off: test it before you turn it on.") }
        }
        if StrategyLab.isCopy(row.strategy) || StrategyLab.hasCopies(row.strategy, all) {
            Card("Test the sessions together", note: "Replays its session copies together on one account, never holding more trades at once than its limit.") {
                WideButton(working == "group" ? "Testing\u{2026}" : "Test the sessions together") { testTogether(row) }.disabled(working != nil)
                if let group {
                    BacktestView(result: RawJSON.dict(group["combined"]), names: { desk.name($0) })
                    ForEach(BacktestWords.groupLines(group, names: { desk.name($0) }), id: \.self) { Text($0).textRole(.bodyM) }
                }
            }
        }
        SweepCard(strategy: row.strategy)
        BestSettingsCard(strategy: row.strategy, use: edit)
        Card("Walk-forward test", note: WalkForwardWords.intro) {
            WideButton(working == "walk" ? "Testing\u{2026}" : "Walk-forward test") {
                run("walk") { client in walk = try await client.walkForward(row.id) }
            }
            .disabled(working != nil)
            if let walk { ForEach(Array(WalkForwardWords.lines(walk, currency: currency).enumerated()), id: \.offset) { i, line in Text(line).textRole(i == 0 ? .titleM : .bodyM) } }
        }
        Card("More") {
            WideButton("Duplicate") { Task { await desk.save(model, [StrategyLab.duplicate(row.strategy)], done: "Copy of \(row.name) saved, switched off.") } }
            if !StrategyLab.isCopy(row.strategy), !StrategyLab.hasCopies(row.strategy, all) {
                WideButton(working == "split" ? "Splitting\u{2026}" : "Split by session") { splitting = true }.disabled(working != nil)
            }
            ForEach(notes, id: \.self) { Text($0).textRole(.bodyM) }
            WideButton("Delete strategy", .danger) { removing = true }
        }
        .disabled(desk.busy)
    }

    private func number(_ row: LabRow, _ key: String) -> Double { RawJSON.number(row.stats[key]) ?? 0 }
    private func money(_ row: LabRow, _ key: String, when shown: Bool = true) -> String { shown ? Format.money(number(row, key), currency: currency) : "\u{2014}" }

    private func run(_ what: String, _ work: @escaping (DeskClient) async throws -> Void) {
        guard let client = model.client else { return }
        working = what; problem = nil
        Task {
            do { try await work(client) } catch { problem = model.describe(error) }
            working = nil
        }
    }
    private func split() {
        run("split") { client in
            let done = try await client.splitStrategy(id)
            notes = ["Its session copies are saved under it in the list, each off."] + done.notes
            await desk.load(model)
        }
    }
    private func testTogether(_ row: LabRow) {
        let start = BacktestWords.startBalance(model.state?.balance)
        run("group") { client in
            group = try await client.groupBacktest(row.id, symbol: StrategyBuilder.symbols(row.strategy).first ?? "", money: BacktestWords.body(start: start, compounding: false))
        }
    }
}

// MARK: - testing

/// "Test on recent candles", from a start balance. Never places an order.
struct TestCard: View {
    @EnvironmentObject private var model: AppModel
    var strategy: JSONDoc
    /// The saved strategy is tested by its id; one being built is sent as it is.
    var saved: Bool
    var names: (String) -> String = { $0 }
    var keepHours: (([Int]) -> Void)?
    @State private var start: String?
    @State private var compounding = false
    @State private var testing = false
    @State private var problem: String?
    @State private var result: JSONDoc?
    /// The strategy the result is for, so a changed one never shows an old result.
    @State private var tested: JSONDoc?

    var body: some View {
        let typed = start ?? Format.volume(BacktestWords.startBalance(model.state?.balance)), read = BacktestWords.readStart(typed)
        Card("Test on recent candles", note: "Replays it on the last 1,500 candles. Results are past candles, after costs.") {
            HStack {
                Text(model.state?.currency.isEmpty == false ? "Start balance (\(model.state?.currency ?? ""))" : "Start balance").textRole(.bodyM)
                Spacer()
                TextField("10000", text: Binding(get: { typed }, set: { start = $0; result = nil })).keys(.decimal).multilineTextAlignment(.trailing).fieldBox().frame(width: 140)
                    .accessibilityLabel("Start balance")
            }
            if let why = read.problem { ProblemLine(why) }
            SwitchRow("Compounding", note: compounding ? "Each trade risks its share of the balance at the time, so wins and losses grow or shrink the next trade." : "Off: every trade risks its share of the start balance.",
                      isOn: Binding(get: { compounding }, set: { compounding = $0; result = nil }))
            WideButton(testing ? "Testing\u{2026}" : result == nil ? "Test it" : "Test again") { if let v = read.value { test(v) } }.disabled(testing || read.value == nil)
            if let problem { ProblemLine(problem) }
            if let result, RawJSON.same(tested, strategy) { BacktestView(result: result, names: names, keepHours: keepHours) }
        }
    }

    private func test(_ balance: Double) {
        guard let client = model.client else { problem = "Connect an MT5 account to test on its candles."; return }
        let asked = strategy, money = BacktestWords.body(start: balance, compounding: compounding)
        testing = true; problem = nil
        Task {
            do {
                let answer = saved ? try await client.backtest(StrategyLab.id(asked), money: money) : try await client.testStrategy(asked, money: money)
                result = answer
                tested = asked
            } catch { problem = model.describe(error) }
            testing = false
        }
    }
}

struct BacktestView: View {
    @EnvironmentObject private var router: Router
    var result: JSONDoc
    var names: (String) -> String = { $0 }
    var keepHours: (([Int]) -> Void)?
    @State private var showHours = false
    @State private var shown = 0

    private var currency: String { RawJSON.text(RawJSON.dict(result["money"])["currency"]) ?? "" }

    var body: some View {
        let verdict = BacktestWords.verdict(result), curves = BacktestWords.curves(result), trust = BacktestWords.trust(result), trades = BacktestWords.trades(result)
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            Text("\(verdict.good ? "\u{25CF}" : "\u{25B2}") \(verdict.text)").textRole(.titleM).foregroundStyle(verdict.good ? Theme.text : Theme.caution)
            Text(verdict.detail).textRole(.bodyM)
            Text(BacktestWords.headline(result)).textRole(.labelL)
            Text("\(BacktestWords.quality(result)). \(BacktestWords.costs(result))").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            ForEach(BacktestWords.dataNotes(result), id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            if !BacktestWords.money(result).isEmpty { Text(BacktestWords.money(result)).textRole(.bodyM) }
            if curves.balance.count > 1 {
                Text("Balance, trade by trade").textRole(.labelM).foregroundStyle(Theme.textMuted)
                CurveLine(values: curves.balance, label: "Balance from \(Format.number(curves.balance[0])) to \(Format.number(curves.balance[curves.balance.count - 1]))")
                Text("Drop below the highest balance: deepest \(Format.money(curves.drop.min() ?? 0, currency: currency))").textRole(.labelM).foregroundStyle(Theme.textMuted)
                CurveLine(values: curves.drop, label: "Drop below the highest balance", color: Theme.down)
            }
            if !trust.isEmpty {
                Text("How far to trust it").textRole(.titleS)
                ForEach(Array(trust.enumerated()), id: \.offset) { _, line in Text(line).textRole(.bodyM) }
            }
            if !BacktestWords.parts(result, "sessions").isEmpty { sessions }
            if !trades.isEmpty {
                WideButton(shown == 0 ? (RawJSON.bool(result["trades_listed_all"]) == true ? "Show all \(trades.count) trades" : "Show the \(trades.count) listed trades") : "Hide the trades") { shown = shown == 0 ? 50 : 0 }
                if shown > 0 {
                    ForEach(Array(trades.suffix(shown).reversed().enumerated()), id: \.offset) { _, t in trade(t) }
                    if trades.count > shown { WideButton("Show 50 more") { shown += 50 } }
                }
            }
        }
    }

    @ViewBuilder private var sessions: some View {
        parts("By session, UK time", "sessions")
        Text(BacktestWords.lostWords(result)).textRole(.bodyM)
        Text("London and New York overlap, so the sessions do not add up to the total.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        WideButton(showHours ? "Hide hours and days" : "Show hours and days") { showHours.toggle() }
        if showHours { parts("Hours, UK time", "blocks"); parts("Days", "days") }
        if let keepHours {
            if let mask = BacktestWords.hours(result) { WideButton("Trade only these hours") { keepHours(mask) } }
            else { Text("No hours made money on 5 or more trades, so there is nothing to keep yet.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
    }

    private func parts(_ title: String, _ key: String) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(title).textRole(.titleS)
            ForEach(BacktestWords.parts(result, key)) { p in
                VStack(alignment: .leading, spacing: 0) {
                    HStack { Text(p.label).textRole(.bodyM); Spacer(); Text(p.total).textRole(.labelL).foregroundStyle(p.lost ? Theme.down : Theme.text) }
                    Text("\(p.trades) trades \u{00B7} won \(p.won) \u{00B7} average \(p.average)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    private func trade(_ t: JSONDoc) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(BacktestWords.tradeTitle(t, names: names)).textRole(.bodyM)
                Spacer()
                Text(BacktestWords.tradeResult(t, currency: currency)).textRole(.labelL).multilineTextAlignment(.trailing)
            }
            Text(BacktestWords.tradePrices(t)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            if let market = RawJSON.text(t["symbol"]) ?? RawJSON.text(result["symbol"]), !market.isEmpty {
                Button("Open \(marketName(market)) on the chart") { router.open(market: market) }.textRole(.labelM).frame(minHeight: Theme.minTap)
            }
            Divider()
        }
    }
}

/// "Try a range of settings".
struct SweepCard: View {
    @EnvironmentObject private var model: AppModel
    var strategy: JSONDoc
    @State private var choices: [Sweep.Choice]?
    @State private var x = ""
    @State private var y = ""
    @State private var grid: JSONDoc?
    @State private var problem: String?
    @State private var work: Task<Void, Never>?

    var body: some View {
        Card("Try a range of settings", note: Sweep.intro) {
            if let choices {
                if choices.count < 2 { Text("This strategy has fewer than two settings to try.").textRole(.bodyM) } else {
                    pick("Across", $x, choices)
                    pick("Down", $y, choices)
                    if x == y { ProblemLine("Pick two different settings.") }
                    WideButton(work == nil ? "Try these settings" : "Trying\u{2026}") { go(choices) }.disabled(work != nil || x == y)
                }
            } else { WideButton("Choose the settings") { load() } }
            if let problem { ProblemLine(problem) }
            if let grid { SweepGrid(grid: grid) }
        }
        .onDisappear { work?.cancel() }
        .onChange(of: StrategyLab.id(strategy)) { _, _ in choices = nil; grid = nil }
    }

    private func pick(_ label: String, _ value: Binding<String>, _ choices: [Sweep.Choice]) -> some View {
        HStack {
            Text(label).textRole(.bodyM)
            Spacer()
            Picker(label, selection: value) { ForEach(choices) { Text($0.label).tag($0.key) } }.pickerStyle(.menu).labelsHidden()
        }
        .frame(minHeight: Theme.minTap)
        .onChange(of: value.wrappedValue) { _, _ in grid = nil }
    }
    private func load() {
        guard let client = model.client else { return }
        problem = nil
        Task {
            do {
                let all = try await client.sweepChoices(strategy)
                x = all.first?.key ?? ""
                y = all.dropFirst().first?.key ?? ""
                choices = all
            } catch { problem = model.describe(error) }
        }
    }
    private func go(_ choices: [Sweep.Choice]) {
        guard let client = model.client, let a = choices.first(where: { $0.key == x }), let b = choices.first(where: { $0.key == y }) else { return }
        problem = nil
        let body = Sweep.body(strategy, a, b, money: BacktestWords.body(start: BacktestWords.startBalance(model.state?.balance), compounding: false))
        work = Task {
            do { let answer = try await client.sweep(body); if !Task.isCancelled { grid = answer } } catch { if !Task.isCancelled { problem = model.describe(error) } }
            work = nil
        }
    }
}

private struct SweepGrid: View {
    var grid: JSONDoc
    var body: some View {
        let across = Sweep.axis(grid, "x"), down = Sweep.axis(grid, "y")
        let words = RawJSON.list(grid["words"]).compactMap { $0 as? String }
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Text("\(BacktestWords.quality(grid)): total R for each pair. \u{2605} marks the best.").textRole(.bodyM)
            Text("\(RawJSON.text(grid["y_label"]) ?? "") going down, \(RawJSON.text(grid["x_label"]) ?? "") going across").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            ScrollView(.horizontal) {
                Grid(alignment: .trailing, horizontalSpacing: Theme.Space.m, verticalSpacing: Theme.Space.s) {
                    GridRow {
                        Text("")
                        ForEach(Array(across.enumerated()), id: \.offset) { _, v in Text(Format.volume(v)).textRole(.labelL) }
                    }
                    ForEach(Array(down.enumerated()), id: \.offset) { r, v in
                        GridRow {
                            Text(Format.volume(v)).textRole(.labelL)
                            ForEach(across.indices, id: \.self) { c in
                                let cell = Sweep.cell(grid, row: r, column: c)
                                Text(cell.text).textRole(.bodyM).accessibilityLabel(cell.why.isEmpty ? cell.text : "Could not be tried: \(cell.why)")
                            }
                        }
                    }
                }
                .padding(.vertical, Theme.Space.xs)
            }
            ForEach(words, id: \.self) { Text($0).textRole(.bodyM) }
        }
    }
}

/// "Find the best settings": chosen on the first half of the candles, judged on the second.
struct BestSettingsCard: View {
    @EnvironmentObject private var model: AppModel
    var strategy: JSONDoc
    var use: (JSONDoc) -> Void
    @State private var answer: JSONDoc?
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        Card("Find the best settings", note: "Tries variations on the first half of the candles and judges them on the second half. Nothing is saved.") {
            WideButton(busy ? "Trying\u{2026}" : "Find the best settings") { go() }.disabled(busy)
            if let problem { ProblemLine(problem) }
            if let answer {
                if let words = RawJSON.text(answer["summary"]), !words.isEmpty { Text(words).textRole(.bodyM) }
                line(RawJSON.dict(answer["current"]), "Now")
                ForEach(Array(RawJSON.list(answer["ranked"]).prefix(5).enumerated()), id: \.offset) { i, item in
                    let row = RawJSON.dict(item)
                    line(row, RawJSON.number(answer["best"]) == Double(i) ? "\u{2605} Best" : "\(i + 1)")
                    if let made = row["strategy"] as? JSONDoc { WideButton("Open these settings to edit") { use(keeping(made)) } }
                }
            }
        }
    }
    /// The variation under this strategy's own name, id and switch.
    private func keeping(_ made: JSONDoc) -> JSONDoc {
        var out = made
        for key in ["id", "name", "enabled", "alert"] { out[key] = strategy[key] }
        return out
    }
    private func line(_ d: JSONDoc, _ mark: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("\(mark): \(RawJSON.text(d["label"]) ?? "")").textRole(.titleS)
            Text("\(BacktestWords.r(RawJSON.number(d["total_r"]) ?? 0)) \u{00B7} \(Format.volume(RawJSON.number(d["trades"]) ?? 0)) trades \u{00B7} first half \(BacktestWords.r(RawJSON.number(d["first_half_r"]) ?? 0)) \u{00B7} second half \(BacktestWords.r(RawJSON.number(d["second_half_r"]) ?? 0))\(RawJSON.bool(d["holds"]) == true ? " \u{00B7} \u{25CF} held up" : "")")
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
    }
    private func go() {
        guard let client = model.client else { return }
        busy = true; problem = nil
        Task {
            do { answer = try await client.bestSettings(strategy) } catch { problem = model.describe(error) }
            busy = false
        }
    }
}

// MARK: - watched markets and portfolio replay

struct WatchedMarketsView: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var desk: StrategyDesk
    @State private var typed = ""
    @State private var removing: String?

    private var used: Set<String> { Set(desk.rows.filter { $0.mode != .off }.flatMap { StrategyBuilder.symbols($0.strategy) }) }

    var body: some View {
        let name = typed.trimmingCharacters(in: .whitespaces)
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if let problem = desk.problem { ProblemLine(problem) }
                if let note = desk.note { NoteRow(text: note) { desk.note = nil } }
                Card("Watched markets", note: "The engine reads prices only for these. Turning a strategy on adds its market here.") {
                    ForEach(desk.watched, id: \.self) { market in
                        HStack {
                            Text(marketName(model.markets.label(market))).textRole(.bodyL)
                            Spacer()
                            if used.contains(market) { Text("Used by a strategy").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                            else { Button("Remove") { removing = market }.disabled(desk.busy) }
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                    if desk.watched.isEmpty { Text("None yet").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                }
                if model.markets.restricted {
                    Text("This app\u{2019}s markets are fixed: \(model.markets.symbols.map(model.markets.label).joined(separator: ", ")).").textRole(.bodyM)
                } else {
                    Card("Add a market") {
                        TextField("Broker symbol, with any suffix", text: $typed).asTyped().autocorrectionDisabled().fieldBox()
                        let known = model.state?.specs[name] != nil
                        if !name.isEmpty, !known { Text("Your broker\u{2019}s list, as read so far, does not have this name. Check the spelling.").textRole(.bodyS).foregroundStyle(Theme.caution) }
                        WideButton(name.isEmpty ? "Add" : "Add \(name)", .main) {
                            Task {
                                if await desk.write(model, done: "\(name) added.", { live in
                                    var out = live
                                    let now = RawJSON.list(live["symbols"]).compactMap { $0 as? String }
                                    out["symbols"] = now.contains(name) ? now : now + [name]
                                    return out
                                }) { typed = "" }
                            }
                        }
                        .disabled(desk.busy || name.range(of: "^[A-Za-z0-9._+#-]{1,64}$", options: .regularExpression) == nil || desk.watched.contains(name))
                    }
                }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.background)
        .navigationTitle("Watched markets")
        .confirmationDialog("Stop watching \(removing ?? "")?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { market in
            Button("Stop watching", role: .destructive) {
                Task {
                    await desk.write(model, done: "\(market) is no longer watched.") { live in
                        var out = live
                        out["symbols"] = RawJSON.list(live["symbols"]).compactMap { $0 as? String }.filter { $0 != market }
                        return out
                    }
                }
            }
        } message: { _ in Text("Its price is no longer read for strategies. Open trades are not touched.") }
    }
}

struct PortfolioReplayView: View {
    @EnvironmentObject private var model: AppModel
    @State private var picking = false
    @State private var busy = false
    @State private var problem: String?
    @State private var result: JSONDoc?
    @State private var report: URL?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                Card("Portfolio replay", note: "Compare markets and strategies using a research file of bid and ask prices and one shared balance. It never sends an order.") {
                    WideButton(busy ? "Replaying\u{2026}" : "Choose a research file", .main) { picking = true }.disabled(busy)
                    if let problem { ProblemLine(problem) }
                }
                if let result { answer(result) }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.background)
        .navigationTitle("Portfolio replay")
        .fileImporter(isPresented: $picking, allowedContentTypes: [.json, .plainText]) { picked in
            switch picked {
            case let .success(url): run(url)
            case let .failure(error): problem = error.localizedDescription
            }
        }
    }

    @ViewBuilder private func answer(_ result: JSONDoc) -> some View {
        let tested = RawJSON.text(result["version"]) == "native-validation-v1"
        let replay = tested ? RawJSON.dict(result["holdout"]) : result
        let curve = RawJSON.list(replay["curve"]).compactMap { RawJSON.number(RawJSON.dict($0)["equity"]) }
        let currency = RawJSON.text(replay["currency"]) ?? ""
        func cash(_ value: Any?) -> String { RawJSON.number(value).map { Format.money($0, currency: currency) } ?? "\u{2014}" }
        Card(tested ? "Prices held back" : "Exploratory replay") {
            if tested { KeyValueRow(key: "Selected", value: RawJSON.text(result["selected"]) ?? "Cash: nothing qualified") }
            KeyValueRow(key: "Net", value: cash(replay["net"]))
            KeyValueRow(key: "Deepest drop", value: RawJSON.number(replay["max_drawdown_pct"]).map { "\(Format.number($0))%" } ?? "\u{2014}")
            KeyValueRow(key: "Closed trades", value: "\(RawJSON.list(replay["trades"]).count)")
            KeyValueRow(key: "Net with higher costs", value: cash(RawJSON.dict(result["stressed_holdout"])["net"]))
            CurveLine(values: curve, label: "Balance over the replay")
        }
        Card("Markets and costs") {
            ForEach(Array(RawJSON.list(RawJSON.dict(replay["diagnostics"])["by_strategy_symbol"]).enumerated()), id: \.offset) { _, item in
                let row = RawJSON.dict(item), sum = RawJSON.dict(row["summary"])
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(RawJSON.text(row["symbol"]) ?? "") \u{00B7} \(RawJSON.text(row["strategy"]) ?? "")").textRole(.titleS)
                    Text("Net \(cash(sum["net"])) \u{00B7} gross \(cash(sum["gross"])) \u{00B7} commission \(cash(sum["commission"])) \u{00B7} financing \(cash(sum["financing"]))").textRole(.bodyS)
                }
            }
            ForEach(RawJSON.list(replay["limitations"]).compactMap { $0 as? String }, id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            if let print = RawJSON.text(result["input_sha256"]) { Text("Input fingerprint: \(print)").textRole(.bodyS).foregroundStyle(Theme.textMuted).textSelection(.enabled) }
            if let report { ShareLink("Export the full report", item: report).frame(minHeight: Theme.minTap) }
        }
    }

    private func run(_ url: URL) {
        guard let client = model.client else { problem = "Connect an MT5 account first: the replay runs on its engine."; return }
        problem = nil
        let opened = url.startAccessingSecurityScopedResource()
        defer { if opened { url.stopAccessingSecurityScopedResource() } }
        let body: JSONDoc
        do {
            let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size <= 16 * 1024 * 1024 else { problem = "Use a file of at most 16 MB."; return }
            body = try RawJSON.object(try Data(contentsOf: url))
        } catch { problem = "This file could not be read as a research file."; return }
        busy = true
        Task {
            do {
                let answer = try await client.replayPortfolio(body)
                result = answer
                let file = FileManager.default.temporaryDirectory.appendingPathComponent("portfolio-research.json")
                report = (try? RawJSON.data(answer).write(to: file, options: .atomic)) == nil ? nil : file
            } catch { problem = model.describe(error) }
            busy = false
        }
    }
}
