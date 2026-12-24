import DeskKit
import SwiftUI

/// "Build a strategy", three ways in: step by step, in words, or from Pine.
/// Each keeps what was typed while another is looked at. Nothing is saved
/// until Save, and a new one is always saved switched off or on Alert, never Auto.
struct BuilderView: View {
    private enum Way: String, CaseIterable { case steps = "Step by step", words = "In words", pine = "From Pine" }

    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var desk: StrategyDesk
    var start: JSONDoc
    var isNew: Bool
    var saved: (String) -> Void
    @State private var way = Way.steps
    @State private var strategy: JSONDoc
    @State private var step = 1
    @State private var words = ""
    @State private var pine = ""
    @State private var refused: String?
    @State private var leaving = false
    @State private var turningOn: LabRow?

    init(desk: StrategyDesk, start: JSONDoc, isNew: Bool, saved: @escaping (String) -> Void) {
        self.desk = desk; self.start = start; self.isNew = isNew; self.saved = saved
        _strategy = State(initialValue: start)
    }

    private var changed: Bool { !RawJSON.same(strategy, start) || !words.isEmpty || !pine.isEmpty }
    private var armed: Bool { model.state?.engine.armed ?? false }
    private var last: Int { StrategyBuilder.steps.count }

    var body: some View {
        NavigationStack {
            ScrollViewReader { page in
                ScrollView {
                    VStack(alignment: .leading, spacing: Theme.Space.l) {
                        if isNew { ChoiceBar(options: Way.allCases.map { (value: $0, label: $0.rawValue) }, selection: $way) }
                        switch way {
                        case .steps: steps
                        case .words: ReadStrategyView(pine: false, text: $words) { open($0) }
                        case .pine: ReadStrategyView(pine: true, text: $pine) { open($0) }
                        }
                    }
                    .id("top")
                    .padding(Theme.Space.l)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .hidesKeyboardOnScroll()
                .onChange(of: step) { _, _ in page.scrollTo("top", anchor: .top) }
            }
            .background(Theme.background)
            .navigationTitle(isNew ? "Build a strategy" : "Edit strategy")
            .smallTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { if changed { leaving = true } else { dismiss() } } }
                if way == .steps, !isNew || step == last {
                    ToolbarItem(placement: .confirmationAction) { Button("Save", action: save).disabled(desk.busy || !StrategyBuilder.problems(strategy, step: last).isEmpty) }
                }
            }
        }
        .interactiveDismissDisabled(changed)
        .confirmationDialog("Leave without saving?", isPresented: $leaving, titleVisibility: .visible) {
            Button("Leave without saving", role: .destructive) { dismiss() }
            Button("Keep editing", role: .cancel) {}
        }
        .turningOn($turningOn, armed: armed) { _ in strategy = StrategyBuilder.setRunMode(strategy, .auto) }
    }

    /// A strategy that was read opens at the first step, to be checked, tested and saved.
    private func open(_ read: JSONDoc) {
        strategy = read
        step = 1
        way = .steps
    }

    // MARK: - the steps

    @ViewBuilder private var steps: some View {
        let problems = StrategyBuilder.problems(strategy, step: step)
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text("Step \(step) of \(last)").textRole(.labelM).foregroundStyle(Theme.textMuted)
            HStack {
                Heading(StrategyBuilder.steps[step - 1])
                Spacer()
                Menu("All steps") {
                    ForEach(1...last, id: \.self) { n in Button("\(n == step ? "\u{2713} " : "")\(n). \(StrategyBuilder.steps[n - 1])") { step = n } }
                }
                .frame(minHeight: Theme.minTap)
            }
            ProgressView(value: Double(step), total: Double(last)).accessibilityHidden(true)
        }
        if step < last {
            ForEach(StrategySteps.groups(strategy, step: step, watched: desk.watched)) { group in GroupCard(group: group) { strategy = $0 } }
        } else { review }
        ForEach(problems, id: \.self) { ProblemLine($0) }
        if let refused { ProblemLine(refused) }
        if let problem = desk.problem { ProblemLine(problem) }
        HStack(spacing: Theme.Space.m) {
            WideButton("Back") { step -= 1 }.disabled(step == 1)
            if step < last { WideButton("Next", .main) { step += 1 }.disabled(!problems.isEmpty) }
            else { WideButton(desk.busy ? "Saving\u{2026}" : "Save", .main, action: save).disabled(desk.busy || !problems.isEmpty) }
        }
    }

    @ViewBuilder private var review: some View {
        Card("What it will do") {
            ForEach(Array(StrategyBuilder.summary(strategy).enumerated()), id: \.offset) { _, line in Text(line).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
        }
        TestCard(strategy: strategy, saved: false)
        SweepCard(strategy: strategy)
        Card("When the setup appears") {
            ModeBar(mode: StrategyBuilder.runMode(strategy), enabled: true) { mode in
                if mode == .auto { if StrategyBuilder.runMode(strategy) != .auto { turningOn = LabRow(strategy: strategy) } }
                else { strategy = StrategyBuilder.setRunMode(strategy, mode) }
            }
            Text(StrategyBuilder.runMode(strategy).sentence).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            if isNew { Text(StrategyReading.saveHint).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
    }

    private func save() {
        guard let client = model.client else { refused = "Connect an MT5 account to save a strategy on it."; return }
        let mine = strategy
        refused = nil
        Task {
            do { if let why = try await client.strategyProblem(mine) { refused = why; return } } catch { refused = model.describe(error); return }
            let name = RawJSON.text(mine["name"]) ?? "The strategy"
            if await desk.save(model, [mine], done: "\(name) saved. It is on \(StrategyBuilder.runMode(mine).label).") {
                saved(StrategyLab.id(mine))
                dismiss()
            }
        }
    }
}

/// One box of a step, with its own add and remove.
struct GroupCard: View {
    var group: FieldGroup
    var change: (JSONDoc) -> Void
    @State private var open = false

    var body: some View {
        Card {
            if group.folded {
                DisclosureGroup(isExpanded: $open) { inside } label: { Text(group.title).textRole(.titleM).frame(minHeight: Theme.minTap) }
            } else {
                Text(group.title).textRole(.titleM).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
                inside
            }
        }
    }

    @ViewBuilder private var inside: some View {
        if let note = group.note { Text(note).textRole(.bodyM).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true) }
        FieldsView(fields: group.fields, change: change)
        if let add = group.add { WideButton(add.label) { change(add.result) } }
        if let remove = group.remove { WideButton(remove.label, .danger) { change(remove.result) } }
    }
}

/// A strategy started from words or from Pine: exactly what was read, and what was not.
private struct ReadStrategyView: View {
    @EnvironmentObject private var model: AppModel
    var pine: Bool
    @Binding var text: String
    var open: (JSONDoc) -> Void
    @State private var busy = false
    @State private var problem: String?
    @State private var reading: StrategyReading?

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            Text(pine ? StrategyReading.pineLine : StrategyReading.wordsLine).textRole(.bodyM)
            Text("For learning and testing only, not financial advice. Rules and tests can be wrong, and you stay responsible for every trade.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            if !pine {
                Chips(options: StrategyReading.examples.map { (value: $0.text, label: $0.label) }, picked: { $0 == text }) { text = $0 }
            }
            TextEditor(text: $text)
                .font(pine ? .system(.body, design: .monospaced) : .body)
                .autocorrectionDisabled(pine)
                .frame(minHeight: pine ? 220 : 120)
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
                .accessibilityLabel(pine ? "Pine source" : "Your strategy")
            WideButton(busy ? "Reading\u{2026}" : pine ? "Convert" : "Read it", .main) { read() }
                .disabled(busy || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            if let problem { ProblemLine(problem) }
            if let reading { answer(reading) }
        }
        .onChange(of: text) { _, _ in reading = nil }
    }

    @ViewBuilder private func answer(_ reading: StrategyReading) -> some View {
        if reading.strategy == nil { ProblemLine(StrategyReading.none(pine: pine)) }
        if !reading.read.isEmpty {
            Card("What we read") {
                ForEach(Array(reading.read.enumerated()), id: \.offset) { _, line in Text(line.text).textRole(.bodyM).foregroundStyle(line.isDefault ? Theme.textMuted : Theme.text) }
            }
        }
        if !reading.unread.isEmpty {
            Card(pine ? "Not converted" : StrategyReading.unreadHeading) { ForEach(reading.unread, id: \.self) { ProblemLine($0) } }
        }
        if let made = reading.strategy {
            Text(StrategyReading.saveHint).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            WideButton("Review, test and save", .main) { open(made) }
        }
    }

    private func read() {
        guard let client = model.client else { problem = "Connect an MT5 account first: its engine reads the strategy."; return }
        let asked = text
        busy = true; problem = nil
        Task {
            do {
                let answer = pine ? try await client.importPineStrategy(asked) : try await client.readStrategy(asked)
                if asked == text { reading = answer }
            } catch { problem = model.describe(error) }
            busy = false
        }
    }
}

// MARK: - ready-made

private struct SetupNumbers: View {
    var result: LibraryResult
    var body: some View {
        Text(result.numbers).textRole(.bodyS).fixedSize(horizontal: false, vertical: true)
        Text(result.halves).textRole(.bodyS).foregroundStyle(Theme.textMuted)
        CurveLine(values: result.curve, label: "Result over the test: \(BacktestWords.r(result.totalR))")
    }
}

struct ReadyMadeView: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var desk: StrategyDesk
    var open: (String) -> Void
    var tune: (JSONDoc) -> Void
    @State private var packed = true
    @State private var market = ""
    @State private var filter = StrategyLibrary.Filter()
    @State private var filters = false

    private var broker: [String] { model.state?.specs.keys.sorted() ?? [] }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            ChoiceBar(options: [(value: true, label: "Packs by market"), (value: false, label: "All strategies")], selection: $packed)
            if packed { packs } else { library }
        }
        .task { await desk.loadReady(model) }
    }

    @ViewBuilder private var packs: some View {
        if let all = desk.packs {
            Text(MarketPack.note).textRole(.bodyM).foregroundStyle(Theme.textMuted)
            Chips(options: all.map { (value: $0.symbol, label: "\($0.label) (\($0.setups.count))") }, picked: { $0 == (market.isEmpty ? all.first?.symbol : market) }) { market = $0 }
            if let pack = all.first(where: { $0.symbol == market }) ?? all.first {
                Card("\(pack.label) pack") {
                    Text("\(pack.members.count) of \(Format.volume(pack.tested)) tested \u{00B7} \(BacktestWords.r(pack.totalR)) together \u{00B7} average profit factor \(Format.number(pack.factor)) \u{00B7} deepest drop \(BacktestWords.r(-abs(pack.dropR)))").textRole(.bodyM)
                    CurveLine(values: pack.curve, label: "The pack\u{2019}s result over the test: \(BacktestWords.r(pack.totalR))")
                    if !pack.members.isEmpty {
                        WideButton("Load the pack (\(pack.members.count), on Alert)", .main) {
                            let made = pack.members.map { $0.made(broker: broker) }
                            Task { await desk.save(model, made, done: "\(pack.label) pack loaded on Alert.") }
                        }
                        .disabled(desk.busy)
                    }
                }
                ForEach(pack.setups) { setup in SetupCard(setup: setup, busy: desk.busy, add: { add(setup) }, tune: { tune(setup.made(broker: broker)) }) }
            }
        } else { waiting }
    }
    private func add(_ setup: TestedSetup) { Task { await desk.save(model, [setup.made(broker: broker)], done: "\(setup.name) added on Alert.") } }

    @ViewBuilder private var waiting: some View { if desk.problem == nil { ProgressView("Loading\u{2026}") } }

    @ViewBuilder private var library: some View {
        if let library = desk.library {
            HStack(spacing: Theme.Space.s) {
                TextField("Search strategies and markets", text: $filter.query).asTyped().autocorrectionDisabled()
                if !filter.query.isEmpty { ClearButton { filter.query = "" } }
            }
            .fieldBox()
            DisclosureGroup("Filter and sort", isExpanded: $filters) {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    Chips(options: StrategyLibrary.assets.map { (value: $0.0, label: $0.1) }, picked: { $0 == filter.asset }) { filter.asset = $0; filter.market = "" }
                    picker("Market", $filter.market, [("", "Any market")] + library.markets(asset: filter.asset).map { ($0, library.label($0)) })
                    picker("Timeframe", $filter.timeframe, [("", "Any timeframe")] + library.timeframes.map { ($0, $0) })
                    picker("Result", $filter.status, StrategyLibrary.statuses)
                    picker("Sort by", $filter.sort, StrategyLibrary.Sort.allCases.map { ($0, $0.rawValue) })
                }
                .padding(.top, Theme.Space.s)
            }
            let shown = library.shown(filter)
            Text("\(shown.count) of \(library.strategies.count) strategies").textRole(.labelM).foregroundStyle(Theme.textMuted)
            if shown.isEmpty { WideButton("Clear the filters") { filter = StrategyLibrary.Filter() } }
            LazyVStack(spacing: Theme.Space.l) {
                ForEach(shown) { s in
                    Card {
                        Button { open(s.id) } label: {
                            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                                HStack { Text(s.name).textRole(.titleM); Spacer(); Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true) }
                                Text(s.line).textRole(.bodyS).foregroundStyle(Theme.textMuted).multilineTextAlignment(.leading)
                                if let lead = s.lead {
                                    Text("\(lead.verdictWords) \u{00B7} \(library.label(lead.symbol)) \(lead.timeframe) \u{00B7} \(BacktestWords.r(lead.totalR))").textRole(.labelL)
                                }
                            }
                            .foregroundStyle(Theme.text)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        } else { waiting }
    }
    private func picker<V: Hashable>(_ label: String, _ value: Binding<V>, _ options: [(V, String)]) -> some View {
        HStack {
            Text(label).textRole(.bodyM)
            Spacer()
            Picker(label, selection: value) { ForEach(Array(options.enumerated()), id: \.offset) { _, o in Text(o.1).tag(o.0) } }.pickerStyle(.menu).labelsHidden()
        }
        .frame(minHeight: Theme.minTap)
    }
}

private struct SetupCard: View {
    var setup: TestedSetup
    var busy: Bool
    var best = false
    var add: () -> Void
    var tune: () -> Void

    var body: some View {
        Card {
            Text("\(best ? "\u{2605} " : "")\(setup.name)\(setup.result.timeframe.isEmpty ? "" : " \u{00B7} \(setup.result.timeframe)")").textRole(.titleM)
            Text("\(setup.badge)\(setup.family.isEmpty ? "" : " \u{00B7} \(setup.family)")").textRole(.labelL)
            if !setup.line.isEmpty { Text(setup.line).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            SetupNumbers(result: setup.result)
            HStack(spacing: Theme.Space.m) {
                WideButton("Add on Alert", .main, action: add)
                WideButton("Change it first", action: tune)
            }
            .disabled(busy)
        }
    }
}

/// One ready-made strategy: how it works, what it did, and putting it on your markets.
struct LibraryPage: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var desk: StrategyDesk
    var id: String
    var tune: (JSONDoc) -> Void
    @State private var picked: [String] = []
    @State private var timeframe = ""

    private var broker: [String] { model.state?.specs.keys.sorted() ?? [] }
    private func name(_ symbol: String) -> String? { broker.isEmpty ? symbol : BrandSymbols.resolve(symbol, broker: broker) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if let library = desk.library, let s = library.strategies.first(where: { $0.id == id }) { page(library, s) }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.background)
        .navigationTitle(desk.library?.strategies.first { $0.id == id }?.name ?? "Ready-made strategy")
    }

    @ViewBuilder private func page(_ library: StrategyLibrary, _ s: LibraryStrategy) -> some View {
        let offered = StrategyLab.markets(of: s).filter { m in name(m).map(model.markets.allows) ?? false }
        let markets = picked.isEmpty ? Array(offered.prefix(1)) : picked
        let frames = s.timeframes(for: markets)
        let frame = frames.contains(timeframe) ? timeframe : frames.contains(s.lead?.timeframe ?? "") ? s.lead?.timeframe ?? "" : frames.first ?? s.timeframe
        if let problem = desk.problem { ProblemLine(problem) }
        if let note = desk.note { NoteRow(text: note) { desk.note = nil } }
        Card("How it works", note: s.line) {
            ForEach(s.how, id: \.self) { Text($0).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
            if !s.origin.isEmpty { Text(s.origin).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
        Card("Use it", note: "Choose its markets and timeframe. It starts on Alert: it tells you, and you place it.") {
            if offered.isEmpty { ProblemLine("Your broker does not list a market this was tested on.") } else {
                Chips(options: offered.map { (value: $0, label: library.label($0)) }, picked: { markets.contains($0) }) { tap in
                    let next = DocField.toggled(markets, tap)
                    // Markets with no timeframe in common cannot be added together.
                    picked = next.isEmpty || s.timeframes(for: next).isEmpty ? [tap] : next
                }
                if frames.count > 1 { Chips(options: frames.map { (value: $0, label: $0) }, picked: { $0 == frame }) { timeframe = $0 } }
                let results = s.all.filter { markets.contains($0.symbol) && $0.timeframe == frame }
                if !results.contains(where: \.proven) { ProblemLine(StrategyLibrary.notProven) }
                let made = { s.made(on: markets.compactMap(name), timeframe: frame) }
                WideButton("Add on Alert", .main) { Task { await desk.save(model, [made()], done: "\(s.name) added on Alert.") } }
                WideButton("Change it first") { tune(made()) }
            }
        }
        .disabled(desk.busy)
        Card("What it did", note: library.note.isEmpty ? nil : library.note) {
            ForEach(s.all) { r in
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text("\(library.label(r.symbol)) \(r.timeframe) \u{00B7} \(r.verdictWords)").textRole(.titleS)
                    if r.verdict != "no_history" {
                        SetupNumbers(result: r)
                        Text("\(period(r)) \(r.costWords)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    Divider()
                }
            }
        }
    }
    private func period(_ r: LibraryResult) -> String {
        guard r.from > 0, r.to > 0 else { return "" }
        let style = Date.FormatStyle().month(.abbreviated).year()
        return "\(Date(timeIntervalSince1970: r.from).formatted(style)) to \(Date(timeIntervalSince1970: r.to).formatted(style))."
    }
}

// MARK: - the finder

struct FinderView: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var desk: StrategyDesk
    var tune: (JSONDoc) -> Void
    @State private var prompt = ""
    @State private var symbol = ""
    @State private var timeframe = "H1"
    @State private var style = "smooth"
    @State private var busy = false
    @State private var problem: String?
    @State private var found: StrategyFinder?

    private var broker: [String] { model.state?.specs.keys.sorted() ?? [] }
    private var markets: [String] { model.markets.offer(desk.watched.isEmpty ? Array(broker.prefix(20)) : desk.watched) }
    private var market: String { symbol.isEmpty ? markets.first ?? "" : symbol }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            Card("AI finder", note: "Say what you want. The engine makes up to 6 strategies, tests each one on your broker\u{2019}s own candles, and puts those that did best on unseen candles first. Nothing is saved.") {
                Chips(options: StrategyFinder.goals.map { (value: $0.prompt, label: $0.label) }, picked: { $0 == prompt }) { goal in
                    guard let g = StrategyFinder.goals.first(where: { $0.prompt == goal }) else { return }
                    prompt = g.prompt
                    timeframe = g.timeframe
                    if let name = broker.isEmpty ? g.symbol : BrandSymbols.resolve(g.symbol, broker: broker), model.markets.allows(name) { symbol = name }
                }
                TextField("What you want, in plain English", text: $prompt, axis: .vertical).lineLimit(2...6).fieldBox()
                FieldsView(fields: [
                    .choice("market", "Market", market, markets.map { ($0, model.markets.label($0)) }) { ["market": $0] },
                    .choice("timeframe", "Timeframe", timeframe, StrategyBuilder.timeframes.map { ($0, $0) }) { ["timeframe": $0] },
                    .choice("style", "Style", style, StrategyFinder.styles) { ["style": $0] },
                ]) { change in
                    if let v = change["market"] as? String { symbol = v }
                    if let v = change["timeframe"] as? String { timeframe = v }
                    if let v = change["style"] as? String { style = v }
                }
                WideButton(busy ? "Making and testing\u{2026}" : "Find strategies", .main) { find() }
                    .disabled(busy || market.isEmpty || prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                if let problem { ProblemLine(problem) }
            }
            if let found {
                if !found.summary.isEmpty { Text(found.summary).textRole(.bodyM) }
                ForEach(Array(found.found.enumerated()), id: \.offset) { i, setup in
                    SetupCard(setup: setup, busy: desk.busy, best: found.best == i, add: {
                        Task { await desk.save(model, [setup.made(broker: broker)], done: "\(setup.name) added on Alert.") }
                    }, tune: { tune(setup.made(broker: broker)) })
                }
            }
        }
    }

    private func find() {
        guard let client = model.client else { return }
        let body = StrategyFinder.body(prompt: prompt.trimmingCharacters(in: .whitespacesAndNewlines), symbol: market, timeframe: timeframe, style: style, risk: 0.5)
        busy = true; problem = nil
        Task {
            do { found = try await client.findStrategies(body) } catch { problem = model.describe(error) }
            busy = false
        }
    }
}
