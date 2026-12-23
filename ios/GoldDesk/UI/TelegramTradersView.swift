import DeskKit
import SwiftUI

/// The brand's back-tested Telegram traders, each with a switch that follows
/// only that trader on this engine.
struct TelegramTradersView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss

    /// Ask me or Auto, chosen before a channel that is Off is followed.
    private struct Choice: Identifiable { var trader: TelegramTrader; var sources: [String]?; var id: String { trader.id } }

    @State private var traders: [TelegramTrader] = []
    @State private var brandNote = ""
    @State private var follows: [Int64: ChannelFollow]?
    @State private var loaded = false
    @State private var archived = false
    @State private var open: String?
    @State private var busy: String?
    @State private var problem: String?
    @State private var note: String?
    @State private var risky: TelegramTrader?
    @State private var choice: Choice?
    @State private var editing: TelegramTrader?

    private var placed: [TelegramTrader] { follows.map { f in traders.map { $0.placed(f) } } ?? traders }

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: Theme.Space.l) {
                    if !hub.signedIn {
                        Card("Sign in to see them", note: "The results come from \(hub.brandName).") { WideButton("Sign in", .main) { dismiss(); router.open(.profile) } }
                    } else { list }
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle("Back-tested traders")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .task(id: "\(hub.signedIn)|\(model.client != nil)") { await load() }
        .sheet(item: $editing) { t in
            TraderRulesSheet(trader: t, rules: follows?[t.channelId]?.rules(for: t.rulesTag)) { said in note = said; Task { await readFollows() } }
                .environmentObject(model).sheetRoom(width: 460, height: 640)
        }
        .confirmationDialog("Follow a trader the test says to skip?", isPresented: Binding(get: { risky != nil }, set: { if !$0 { risky = nil } }), titleVisibility: .visible, presenting: risky) { t in
            Button("Follow anyway", role: .destructive) { turn(t, on: true) }
            Button("Do not follow", role: .cancel) {}
        } message: { t in Text("\(t.name): \(t.verdictMeaning)") }
        .confirmationDialog("How should these trades be taken?", isPresented: Binding(get: { choice != nil }, set: { if !$0 { choice = nil } }), titleVisibility: .visible, presenting: choice) { c in
            Button("Ask me before each trade") { start(c, .askMe) }
            Button("Auto: place them without asking") { start(c, .auto) }
            Button("Cancel", role: .cancel) {}
        } message: { c in Text("\(c.trader.name) on \(c.trader.channel). The channel is Off now.") }
    }

    @ViewBuilder private var list: some View {
        Text("Educational and testing software only, not financial advice. Past results do not say what comes next.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
        if !brandNote.isEmpty { Text(brandNote).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
        if let note { NoteRow(text: note) { self.note = nil } }
        if let problem { ProblemLine(problem) }
        if model.client == nil { ProblemLine("Connect an MT5 account to follow a trader.") }
        if !loaded { ProgressView() } else if traders.isEmpty && problem == nil {
            EmptyCard(title: "No traders yet", message: "\(hub.brandName) has not published any test results.")
        }
        if traders.contains(where: \.archived) { SwitchRow("Show archived", note: "Traders who have stopped posting.", isOn: $archived) }
        ForEach(placed.filter { archived || !$0.archived }) { t in card(t) }
    }

    private func card(_ t: TelegramTrader) -> some View {
        let f = follows?[t.channelId], on = f?.follows(t.source) == true, r = t.result
        return Card {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(t.name).textRole(.titleM)
                    if t.name != t.channel { Text(t.channel).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                }
                Spacer()
                Text(t.verdictWords).textRole(.labelL)
            }
            Text(t.line).textRole(.bodyM)
            if !t.archived {
                SwitchRow("Follow", note: on ? how(f, t) : nil,
                          isOn: Binding(get: { on }, set: { want in if want && t.verdict == "skip" { risky = t } else { turn(t, on: want) } }))
                    .disabled(busy != nil || follows == nil)
            }
            Button(open == t.id ? "Hide the details" : "Show the details") { open = open == t.id ? nil : t.id }.frame(minHeight: Theme.minTap)
            if open == t.id {
                Text(t.verdictMeaning).textRole(.bodyM)
                KeyValueRow(key: "Tested", value: t.period)
                KeyValueRow(key: "Calls and trades", value: "\(t.signals) and \(r.filled)")
                KeyValueRow(key: "Average trade", value: TelegramTrader.r(r.avgR))
                KeyValueRow(key: "Worst run down", value: TelegramTrader.r(-abs(r.worstR)))
                KeyValueRow(key: "First and second half", value: "\(TelegramTrader.r(r.firstR)) and \(TelegramTrader.r(r.secondR))")
                Text("Tested as: \(t.baseline.words)").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                if let best = t.best {
                    Text(bestWords(best)).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                }
                if let tag = t.rulesTag, f != nil {
                    let own = f?.rules(for: tag)?.words ?? []
                    Text(own.isEmpty ? "Traded by the channel\u{2019}s rules." : "Own rules: \(own.joined(separator: ". ")).").textRole(.bodyM)
                    WideButton("This trader\u{2019}s rules\u{2026}") { editing = t }.disabled(busy != nil)
                }
            }
        }
    }

    private func bestWords(_ best: TelegramTrader.Setting) -> String {
        var words = "Best in the test: " + best.words
        if let sum = best.sumR { words += " " + TelegramTrader.r(sum) }
        if let trades = best.trades { words += " over \(trades) trades." }
        return words
    }

    private func how(_ f: ChannelFollow?, _ t: TelegramTrader) -> String {
        let mode = f?.mode == "auto" ? "Auto" : "Ask me"
        return f?.sources.isEmpty == true && t.source != nil ? mode + ", with everyone in this channel" : mode
    }

    // MARK: - actions

    private func load() async {
        guard hub.signedIn else { return }
        let (read, wrong) = await hubLoad(hub) { try await $0.telegramTraders() }
        if let read { traders = read.traders; brandNote = read.note }
        problem = wrong
        loaded = true
        await readFollows()
    }

    private func readFollows() async {
        guard let client = model.client else { follows = nil; return }
        do {
            let read = try await client.channelFollows()
            if model.client === client { follows = read }
        } catch { problem = "Who you follow did not load. \(model.describe(error))" }
    }

    private func turn(_ t: TelegramTrader, on: Bool) {
        // Asked once this has finished, or its answer would find the page still busy.
        var next: Choice?
        work(t, then: { choice = next }) { client in
            let now = try await client.channelFollows()[t.channelId] ?? ChannelFollow()
            let known = placed.filter { $0.channelId == t.channelId }.compactMap(\.source)
            switch now.turning(t.source, on: on, known: known) {
            case .none: break
            case .follow(let sources):
                try await client.setChannelSources(t.channelId, sources)
                note = on ? "Following \(t.name)." : "No longer following \(t.name)."
            case .choose(let sources): next = Choice(trader: t, sources: sources)
            case .off:
                try await client.setChannelMode(t.channelId, .off)
                note = "No longer following \(t.name). \(t.channel) is Off."
            }
        }
    }

    /// The channel stays Off until its list of traders is safely in place.
    private func start(_ c: Choice, _ mode: ChannelMode) {
        work(c.trader) { client in
            try await client.addChannel(c.trader.channelId, name: c.trader.channel)
            if let sources = c.sources { try await client.setChannelSources(c.trader.channelId, sources) }
            try await client.setChannelMode(c.trader.channelId, mode)
            note = "Following \(c.trader.name), set to \(mode.label)."
        }
    }

    private func work(_ t: TelegramTrader, then: @escaping @MainActor () -> Void = {}, _ run: @escaping @MainActor (DeskClient) async throws -> Void) {
        guard busy == nil, let client = model.client else { return }
        busy = t.id; problem = nil; note = nil
        Task {
            do { try await run(client) } catch { problem = "\(t.name) was not changed. \(model.describe(error))" }
            await readFollows()
            await model.refreshSignals()
            busy = nil
            then()
        }
    }
}

/// One trader's own rules. What is left on "Channel's" follows the channel.
struct TraderRulesSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var trader: TelegramTrader
    var done: (String) -> Void
    private let start: TraderRules
    @State private var rules: TraderRules
    @State private var owner: DeskClient?
    @State private var busy = false
    @State private var problem: String?
    @State private var clearing = false

    init(trader: TelegramTrader, rules: TraderRules?, done: @escaping (String) -> Void) {
        self.trader = trader; self.done = done
        start = rules ?? TraderRules()
        _rules = State(initialValue: rules ?? TraderRules())
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    Card(rules == start ? "Now" : "After saving") {
                        Text(rules.words.isEmpty ? "Everything follows the channel\u{2019}s rules." : rules.words.joined(separator: ". ") + ".").textRole(.bodyM)
                    }
                    entry
                    exit
                    limits
                    if let wrong = rules.problem ?? problem { ProblemLine(wrong) }
                    WideButton(busy ? "Saving\u{2026}" : "Save rules", .main) { save(rules) }.disabled(busy || rules == start || rules.problem != nil)
                    if !start.isEmpty { WideButton("Follow the channel for everything", .danger) { clearing = true }.disabled(busy) }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle(trader.name)
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } }
        }
        .interactiveDismissDisabled(busy || rules != start)
        .onAppear { if owner == nil { owner = model.client } }
        .confirmationDialog("Remove this trader\u{2019}s own rules?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Remove them", role: .destructive) { save(nil) }
            Button("Keep them", role: .cancel) {}
        }
    }

    private var entry: some View {
        Card("Entry") {
            ChoiceList(options: [(value: String?.none, label: "Channel\u{2019}s"), (value: "edge", label: "Near edge of the zone"), (value: "middle", label: "Middle"), (value: "far", label: "Far edge"), (value: "split", label: "One at each edge")], selection: $rules.entry)
            NumberRow(label: "Layers (0 is the channel\u{2019}s)", value: Double(rules.layers)) { rules.layers = whole($0) }
            if rules.layers > 1 { NumberRow(label: "Pips between layers", value: rules.gapPips) { rules.gapPips = $0 } }
            NumberRow(label: "Biggest stop, pips (0 is any)", value: rules.maxStopPips) { rules.maxStopPips = $0 }
            only("Add layers only when told to", $rules.layersWhenTold)
        }
    }

    private var exit: some View {
        Card("Exit") {
            NumberRow(label: "Close at TP1, percent (0 is the channel\u{2019}s)", value: rules.firstClosePct) { rules.firstClosePct = $0 }
            choice("Stop to the entry at TP1", $rules.breakevenAtFirst)
            NumberRow(label: "Stop to the entry at this many pips (0 is off)", value: rules.breakevenPips) { rules.breakevenPips = $0 }
            Text("What is left").textRole(.titleS)
            ChoiceList(options: [(value: String?.none, label: "Channel\u{2019}s"), (value: "last_target", label: "To the last target"), (value: "ladder", label: "To the last target, stop stepping up"), (value: "trail", label: "No target, the stop trails")], selection: $rules.runner)
            if rules.runner == "trail" { NumberRow(label: "Trail behind by, pips", value: rules.trailPips) { rules.trailPips = $0 } }
            choice("Follow the trader\u{2019}s updates", $rules.follows)
            only("Close the worst entry first", $rules.closesWorstFirst)
        }
    }

    private var limits: some View {
        Card("Limits") {
            NumberRow(label: "Most trades a day (0 is any)", value: Double(rules.mostADay)) { rules.mostADay = whole($0) }
            NumberRow(label: "Rest after this many losses in a row (0 is off)", value: Double(rules.restLosses)) { rules.restLosses = whole($0) }
            if rules.restLosses > 0 { NumberRow(label: "Rest for, hours", value: rules.restHours) { rules.restHours = $0 } }
            SwitchRow("Only at some hours", note: "UK time.", isOn: Binding(get: { rules.session != nil }, set: { rules.session = $0 ? (from: 7, to: 20) : nil }))
            if let s = rules.session {
                NumberRow(label: "From, hour", value: Double(s.from)) { rules.session = (from: whole($0), to: s.to) }
                NumberRow(label: "To, hour", value: Double(s.to)) { rules.session = (from: s.from, to: whole($0)) }
            }
        }
    }

    private func choice(_ title: String, _ value: Binding<Bool?>) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(title).textRole(.bodyM)
            ChoiceBar(options: [(value: Bool?.none, label: "Channel\u{2019}s"), (value: true, label: "Yes"), (value: false, label: "No")], selection: value)
        }
    }

    /// On, or the channel's own way: the engine has no "off" for these.
    private func only(_ title: String, _ value: Binding<Bool?>) -> some View {
        SwitchRow(title, isOn: Binding(get: { value.wrappedValue == true }, set: { value.wrappedValue = $0 ? true : nil }))
    }

    private func whole(_ v: Double) -> Int { Int(min(max(v, 0), 999).rounded()) }

    private func save(_ next: TraderRules?) {
        guard let tag = trader.rulesTag, let client = owner, model.client === client else { problem = "The account changed. Close this and open it again."; return }
        busy = true; problem = nil
        Task {
            do {
                try await client.setTraderRules(trader.channelId, source: tag, next)
                done(next == nil ? "\(trader.name) follows the channel\u{2019}s rules." : "Saved. New trades from \(trader.name) use these rules.")
                dismiss()
            } catch { problem = "Not saved. \(model.describe(error))" }
            busy = false
        }
    }
}
