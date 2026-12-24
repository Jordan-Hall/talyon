import DeskKit
import SwiftUI

/// What the engine does with one trade by itself: trailing its stop, watching
/// for a turn, and closing parts at set prices. Nothing is on until it is saved.
struct TradeAutomationSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var trade: ManagedTrade
    var account: AccountKey
    @State private var trail: TradeTrailStatus?
    @State private var trailEdit: TradeTrail?
    @State private var watch: ReversalGuard?
    @State private var watchFrom = ""
    @State private var plan: PartialPlan?
    @State private var planLoaded = false
    @State private var points = PartialPlan()
    @State private var newPrice = ""
    @State private var newPercent = ""
    @State private var busy = false
    @State private var note: String?
    @State private var problem: String?

    private var spec: CoreSpec? { model.state?.specs[trade.symbol] }
    private var digits: Int { spec?.digits ?? 2 }
    /// It closed, or filled, while this was open.
    private var gone: Bool {
        guard account == model.account, let state = model.state else { return false }
        return state.findTrade(ticket: trade.ticket, pending: trade.pending) == nil
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    Text("\(Format.directionTag(trade.direction)) \(Format.volume(trade.volume)) \(marketName(model.markets.label(trade.symbol))) at \(Format.price(trade.entry, digits: digits))").textRole(.titleM)
                    Text("The app\u{2019}s engine does these, so it has to be running and the account armed.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    if let note { NoteRow(text: note) { self.note = nil } }
                    if gone {
                        Text(trade.pending ? "This order is no longer waiting." : "This trade is no longer open.").textRole(.bodyL)
                    } else {
                        if let problem { ProblemLine(problem) }
                        parts
                        if !trade.pending { trailing; turning }
                    }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle("What it does by itself")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .task { await load() }
    }

    // MARK: - parts

    private var parts: some View {
        Card("Close parts by itself", note: "At each price, part of the trade closes. The percentages are of the trade\u{2019}s size now.") {
            if planLoaded {
                ForEach(Array(points.points.enumerated()), id: \.offset) { i, p in
                    HStack {
                        Text("\(p.done ? "\u{2713} Done: " : "")\(Format.volume(p.percent))% at \(Format.price(p.price, digits: digits))").textRole(.bodyL)
                        Spacer()
                        Button("Remove") { points.points.remove(at: i) }.frame(minHeight: Theme.minTap).disabled(busy)
                    }
                }
                TextField("Price", text: $newPrice).keys(.decimal).fieldBox()
                TextField("Percent to close", text: $newPercent).keys(.decimal).fieldBox()
                WideButton("Add this price") {
                    guard let price = TypedNumber.read(newPrice), let percent = TypedNumber.read(newPercent) else { return }
                    points.points.append(PartialPlan.Point(price: price, percent: percent))
                    newPrice = ""; newPercent = ""
                }
                .disabled((TypedNumber.read(newPrice) ?? 0) <= 0 || (TypedNumber.read(newPercent) ?? 0) <= 0)
                SwitchRow("Then move the stop to the entry", note: "After the first part has closed.", isOn: $points.breakevenAfterFirst)
                if !points.points.isEmpty, let wrong = points.problem(trade, spec) { ProblemLine(wrong) }
                WideButton("Save the prices", .main) {
                    let next = points
                    act("Saved. Parts close by themselves at those prices.") { client in let saved = try await client.setPartialPlan(trade, next); plan = saved; points = saved }
                }
                .disabled(busy || points.problem(trade, spec) != nil || points == plan)
                if plan != nil {
                    WideButton("Turn it off") { act("Off. No part closes by itself.") { client in try await client.clearPartialPlan(trade); plan = nil; points = PartialPlan() } }.disabled(busy)
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
    }

    @ViewBuilder private var trailing: some View {
        if let trail {
            Card("Trailing stop", note: trail.own == nil ? "This trade follows your general trailing and its channel\u{2019}s." : "This trade has its own trailing.") {
                if let locked = trail.locked {
                    Text("Trailing is turned off for \(locked), so it cannot be set here.").textRole(.bodyM)
                } else if let now = trailEdit {
                    SwitchRow("Trail this trade", note: "Off means this trade is never trailed.", isOn: bind(\.on, now))
                    if now.on {
                        ChoiceBar(options: [(value: false, label: "Start in pips"), (value: true, label: "Start in R")], selection: bind(\.startInR, now))
                        NumberRow(label: now.startInR ? "Start after, R of profit" : "Start after, pips of profit", value: now.start) { trailEdit?.start = $0 }
                        ChoiceList(options: TradeTrail.Way.allCases.map { (value: $0, label: $0.label) }, selection: Binding(get: { now.way }, set: { trailEdit?.way = $0; trailEdit?.numbers = [:] }))
                        NumberRow(label: now.way == .fixed ? "Distance, pips" : "Distance if that cannot be worked out, pips", value: now.distance) { trailEdit?.distance = $0 }
                        ForEach(now.fields, id: \.key) { f in NumberRow(label: f.label, value: f.value) { trailEdit?.numbers[f.key] = $0 } }
                        NumberRow(label: "Move only when better by, pips", value: now.step) { trailEdit?.step = $0 }
                    }
                    if let wrong = now.problem { ProblemLine(wrong) }
                    WideButton("Save trailing", .main) { act(now.on ? "Saved. This trade\u{2019}s stop trails by itself." : "Saved. This trade is not trailed.") { client in take(try await client.setTradeTrail(trade.ticket, now)) } }
                        .disabled(busy || now.problem != nil || now == trail.own)
                    WideButton("Cancel") { trailEdit = trail.own }.disabled(busy)
                    if trail.own != nil { WideButton("Use the general trailing") { act("This trade follows the general trailing again.") { client in take(try await client.clearTradeTrail(trade.ticket)) } }.disabled(busy) }
                } else {
                    WideButton("Set its own trailing") { trailEdit = TradeTrail() }
                }
            }
        }
    }

    @ViewBuilder private var turning: some View {
        if let now = watch {
            Card("Watch for a turn", note: "When the trade is in profit and a finished candle turns against it. \(ReversalGuard.source(watchFrom))") {
                SwitchRow("Watch this trade", isOn: guardBind(\.on, now))
                if now.on {
                    NumberRow(label: "Only from this much profit, R", value: now.profitR) { watch?.profitR = $0 }
                    ChoiceBar(options: ReversalGuard.timeframes.map { (value: $0, label: $0) }, selection: guardBind(\.timeframe, now))
                    SwitchRow("Engulfing candle", note: "Its body covers the one before, the other way.", isOn: guardBind(\.engulfing, now))
                    SwitchRow("Pin bar", note: "A long wick where the price was turned away.", isOn: guardBind(\.pinBar, now))
                    SwitchRow("Strong close", note: "A big candle against the trade.", isOn: guardBind(\.strongClose, now))
                    ChoiceList(options: ReversalGuard.actions.map { (value: $0.0, label: $0.1) }, selection: guardBind(\.action, now))
                    if now.action == "take_partial" { NumberRow(label: "Close, percent", value: now.part * 100) { watch?.part = $0 / 100 } }
                }
                if let wrong = now.problem { ProblemLine(wrong) }
                WideButton("Save", .main) { act(now.on ? "Saved. This trade is watched." : "Saved. This trade is not watched.") { client in take(try await client.setReversalGuard(trade.ticket, now)) } }
                    .disabled(busy || now.problem != nil)
                if watchFrom == "trade" { WideButton("Use the usual setting") { act("This trade follows the usual setting again.") { client in take(try await client.clearReversalGuard(trade.ticket)) } }.disabled(busy) }
            }
        }
    }

    // MARK: - work

    private func bind<V>(_ path: WritableKeyPath<TradeTrail, V>, _ now: TradeTrail) -> Binding<V> { Binding(get: { now[keyPath: path] }, set: { trailEdit?[keyPath: path] = $0 }) }
    private func guardBind<V>(_ path: WritableKeyPath<ReversalGuard, V>, _ now: ReversalGuard) -> Binding<V> { Binding(get: { now[keyPath: path] }, set: { watch?[keyPath: path] = $0 }) }
    private func take(_ s: TradeTrailStatus) { trail = s; trailEdit = s.own }
    private func take(_ s: (rule: ReversalGuard, from: String)) { watch = s.rule; watchFrom = s.from }

    private func load() async {
        guard account == model.account, let client = model.client else { problem = "The account changed. Close this and open it again."; return }
        do {
            let found = try await client.partialPlan(trade)
            plan = found; points = found ?? PartialPlan(); planLoaded = true
            guard !trade.pending else { return }
            take(try await client.tradeTrail(trade.ticket))
            take(try await client.reversalGuard(trade.ticket))
        } catch { if !Task.isCancelled { problem = model.describe(error) } }
    }

    private func act(_ done: String, _ work: @escaping @MainActor (DeskClient) async throws -> Void) {
        guard !busy else { return }
        guard account == model.account, let client = model.client else { problem = "The account changed. Nothing was saved."; return }
        busy = true; note = nil; problem = nil
        Task {
            do { try await work(client); note = done; Device.say(done) } catch { problem = "Not saved. \(model.describe(error))" }
            busy = false
        }
    }
}

/// How each channel and strategy has done over the last 30 days.
struct SourceScoresCard: View {
    @EnvironmentObject private var model: AppModel
    @State private var scores: [SourceScore]?
    @State private var coverage = ""
    @State private var problem: String?
    @State private var asked = false

    var body: some View {
        Card("How they have done", note: "Closed trades of the last 30 days, by where they came from.") {
            if let problem { ProblemLine(problem) }
            if let scores {
                if scores.isEmpty { Text("No closed trades in the last 30 days.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                ForEach(Array(scores.enumerated()), id: \.offset) { _, s in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(alignment: .firstTextBaseline) {
                            Text(s.symbol.isEmpty ? s.name : "\(s.name), \(marketName(model.markets.label(s.symbol)))").textRole(.titleS)
                            Spacer()
                            Text(Format.money(s.net, currency: currency)).textRole(.titleS)
                        }
                        ForEach(s.lines(currency), id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                    }
                }
                if !coverage.isEmpty { Text(coverage).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            WideButton(asked ? "Reading\u{2026}" : scores == nil ? "Show results" : "Read again") { read() }.disabled(asked || model.client == nil)
        }
        .onChange(of: model.account) { _, _ in scores = nil; coverage = ""; problem = nil }
    }

    private var currency: String { model.engineState?.currency ?? "" }
    private func read() {
        guard !asked, let client = model.client else { return }
        asked = true; problem = nil
        Task {
            do { let found = try await client.sourceScores(); if model.client === client { scores = found.scores; coverage = found.coverage } } catch { problem = model.describe(error) }
            asked = false
        }
    }
}
