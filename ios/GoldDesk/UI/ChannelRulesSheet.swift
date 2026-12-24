import DeskKit
import SwiftUI

/// How one channel's signals are traded. Nothing changes until Save rules, and
/// a rule this app does not show stays as it is.
struct ChannelRulesSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var channel: SignalChannel

    @State private var saved: ChannelRules?
    @State private var rules: ChannelRules?
    /// The engine these were read from: they are never saved to another.
    @State private var owner: DeskClient?
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false
    @State private var more = false
    @State private var leaving = false

    private var changed: Bool { rules != saved }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    if let note { NoteRow(text: note) { self.note = nil } }
                    if let problem { ProblemLine(problem) }
                    if let now = rules { form(now) } else if problem == nil { ProgressView() }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle(channel.name)
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { if changed { leaving = true } else { dismiss() } }.disabled(busy) } }
        }
        .interactiveDismissDisabled(changed || busy)
        .confirmationDialog("Leave without saving?", isPresented: $leaving, titleVisibility: .visible) {
            Button("Leave without saving", role: .destructive) { dismiss() }
            Button("Stay", role: .cancel) {}
        }
        .task { await load() }
    }

    @ViewBuilder private func form(_ now: ChannelRules) -> some View {
        Card(changed ? "After saving" : "Now") {
            Text(now.exitWords).textRole(.bodyM)
            Text(now.entryWords).textRole(.bodyM)
            Text(now.sizeWords).textRole(.bodyM)
            Text("New trades: \(UKHours.words(now.hours)).").textRole(.bodyM)
        }
        targets(now)
        after(now)
        size(now)
        hours(now)
        entry(now)
        turning(now)
        if let wrong = now.problem { ProblemLine(wrong) }
        HStack(spacing: Theme.Space.s) {
            WideButton("Undo") { rules = saved }.disabled(!changed || busy)
            WideButton(busy ? "Saving\u{2026}" : "Save rules", .main) { save(now) }.disabled(!changed || busy || now.problem != nil)
        }
    }

    // MARK: - sections

    private func targets(_ now: ChannelRules) -> some View {
        Card("Targets", note: "How much closes at each of the channel\u{2019}s targets, and where the stop goes then.") {
            if now.onePerLayer {
                Text("This channel closes one layer at each target. That is set by your desk.").textRole(.bodyM)
            } else {
                ForEach(Array(now.plan.enumerated()), id: \.offset) { i, step in
                    VStack(alignment: .leading, spacing: Theme.Space.s) {
                        HStack {
                            Text("At TP\(step.target)").textRole(.titleS)
                            Spacer()
                            Button("Remove") { change { r in if r.plan.indices.contains(i) { r.plan.remove(at: i) } } }.frame(minHeight: Theme.minTap)
                        }
                        NumberRow(label: "Target number", value: Double(step.target)) { v in at(i) { $0.target = whole(v) } }
                        NumberRow(label: "Close, percent", value: step.closePct) { v in at(i) { $0.closePct = v } }
                        ChoiceList(options: [(value: "keep", label: "Leave the stop"), (value: "breakeven", label: "Stop to the entry"), (value: "previous_target", label: "Stop to the target before")],
                                   selection: Binding(get: { step.stopAfter }, set: { v in at(i) { $0.stopAfter = v } }))
                    }
                    Divider()
                }
                if now.plan.count < 10 {
                    WideButton("Add a target") {
                        change { r in
                            r.plan.append(TakeProfitStep(target: (r.plan.map(\.target).max() ?? 0) + 1, closePct: max(0, min(50, 100 - r.planTotal)), stopAfter: "keep"))
                        }
                    }
                }
            }
            HStack {
                Text("What is left closes at").textRole(.bodyM)
                Spacer()
                Picker("What is left closes at", selection: bind(\.brokerTarget, now)) {
                    Text("No target").tag(0)
                    ForEach(1...max(10, now.brokerTarget), id: \.self) { Text("TP\($0)").tag($0) }
                }
                .pickerStyle(.menu).labelsHidden()
            }
            .frame(minHeight: Theme.minTap)
            SwitchRow("Step the stop up behind each target", isOn: bind(\.stepsUp, now))
            SwitchRow("Close it all when it is too small to split", isOn: bind(\.closesSmall, now))
        }
    }

    private func after(_ now: ChannelRules) -> some View {
        Card("Once the stop is at the entry") {
            if now.trailingAllowed {
                ChoiceList(options: [(value: "hold", label: "Leave it there"), (value: "trail", label: "Trail the stop"), (value: "bank_half_then_trail", label: "Close half, then trail")],
                           selection: bind(\.afterBreakeven, now))
                if now.afterBreakeven != "hold" {
                    NumberRow(label: "Trail behind by, pips", value: now.trailPips) { v in change { $0.trailPips = v } }
                    NumberRow(label: "Or by this many R (0 uses pips)", value: now.trailR) { v in change { $0.trailR = v } }
                }
            } else {
                Text("Trailing is switched off for this channel by your desk.").textRole(.bodyM)
            }
            NumberRow(label: "Lock in after the first target, pips (0 is off)", value: now.lockPips) { v in change { $0.lockPips = v } }
        }
    }

    private func size(_ now: ChannelRules) -> some View {
        Card("How much to risk") {
            ChoiceBar(options: [(value: true, label: "By risk"), (value: false, label: "By lot size")], selection: bind(\.byRisk, now))
            if now.byRisk {
                NumberRow(label: "Risk on each trade idea, %", value: now.riskPct) { v in change { $0.riskPct = v } }
            } else {
                // 0 lots is "by risk" to the engine, so it is not taken here.
                NumberRow(label: "Lots per 100 of balance", value: now.lotsPer100) { v in if v > 0 { change { $0.lotsPer100 = v } } }
                NumberRow(label: "Never risk more than, %", value: now.maxRiskPct) { v in change { $0.maxRiskPct = v } }
            }
        }
    }

    private func hours(_ now: ChannelRules) -> some View {
        let mask = UKHours.shown(now.hours)
        return Card("Hours", note: "When new trades are taken, UK time. Open trades are still looked after at any hour.") {
            Grid(horizontalSpacing: Theme.Space.xs, verticalSpacing: Theme.Space.xs) {
                GridRow {
                    Text("").accessibilityHidden(true)
                    ForEach(UKHours.blocks, id: \.self) { Text($0).textRole(.labelM).foregroundStyle(Theme.textMuted).lineLimit(1).minimumScaleFactor(0.7) }
                }
                ForEach(UKHours.days.indices, id: \.self) { day in
                    GridRow {
                        Text(UKHours.days[day]).textRole(.labelM)
                        ForEach(UKHours.blocks.indices, id: \.self) { block in hour(mask, day, block) }
                    }
                }
            }
            if now.hours != nil { WideButton("Every hour") { change { $0.hours = nil } } }
        }
    }

    private func hour(_ mask: [Int], _ day: Int, _ block: Int) -> some View {
        let on = UKHours.isOn(mask, day: day, block: block)
        return Button {
            if let next = UKHours.flipped(mask, day: day, block: block) {
                change { $0.hours = UKHours.saved(next) }
            } else {
                problem = "Leave at least one block on. To stop this channel, set it to Off."
            }
        } label: {
            Image(systemName: on ? "checkmark" : "minus")
                .foregroundStyle(on ? Theme.text : Theme.textMuted)
                .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(on ? Theme.surfaceRaised : Color.clear))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(on ? Theme.accent : Theme.outline))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(UKHours.days[day]) \(UKHours.blocks[block])")
        .accessibilityValue(on ? "On" : "Off")
    }

    private func entry(_ now: ChannelRules) -> some View {
        Card("Entry and layers") {
            ChoiceBar(options: [(value: "near_edge", label: "Near edge"), (value: "middle", label: "Middle"), (value: "far_edge", label: "Far edge")], selection: bind(\.zoneEntry, now))
            Text("Where in the channel\u{2019}s zone a single entry waits.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            NumberRow(label: "Layers across a zone", value: Double(now.layers)) { v in change { $0.layers = whole(v) } }
            NumberRow(label: "Most layers in one trade", value: Double(now.maxLayers)) { v in change { $0.maxLayers = whole(v) } }
            Button(more ? "Fewer options" : "More options") { more.toggle() }.frame(minHeight: Theme.minTap)
            if more {
                NumberRow(label: "Layers behind a single entry", value: Double(now.ladder)) { v in change { $0.ladder = whole(v) } }
                NumberRow(label: "Pips between layers (0 is the channel\u{2019}s)", value: now.gapPips) { v in change { $0.gapPips = v } }
                NumberRow(label: "Wait for a price this many pips better", value: now.offsetPips) { v in change { $0.offsetPips = v } }
                NumberRow(label: "Smallest stop, pips (0 is the channel\u{2019}s)", value: now.minStopPips) { v in change { $0.minStopPips = v } }
                SwitchRow("Add layers when the channel says so", isOn: bind(\.addsLayers, now))
                ForEach(Array(now.weights.enumerated()), id: \.offset) { i, w in
                    HStack {
                        NumberRow(label: "Share of layer \(i + 1)", value: w) { v in change { r in if r.weights.indices.contains(i) { r.weights[i] = v } } }
                        Button("Remove") { change { r in if r.weights.indices.contains(i) { r.weights.remove(at: i) } } }.frame(minHeight: Theme.minTap)
                    }
                }
                if now.weights.count < 20 { WideButton(now.weights.isEmpty ? "Give layers different sizes" : "Add a layer\u{2019}s share") { change { $0.weights.append(1) } } }
            }
        }
    }

    private func turning(_ now: ChannelRules) -> some View {
        Card("When a candle turns against a trade") {
            ChoiceBar(options: [(value: false, label: "Account\u{2019}s setting"), (value: true, label: "This channel\u{2019}s own")],
                      selection: Binding(get: { now.guardRule != nil }, set: { own in change { $0.guardRule = own ? ReversalGuard() : nil } }))
            if let g = now.guardRule {
                SwitchRow("Watch its trades", isOn: watch(\.on, g))
                if g.on {
                    NumberRow(label: "Only from this much profit, R", value: g.profitR) { v in change { $0.guardRule?.profitR = v } }
                    ChoiceBar(options: ReversalGuard.timeframes.map { (value: $0, label: $0) }, selection: watch(\.timeframe, g))
                    SwitchRow("Engulfing candle", isOn: watch(\.engulfing, g))
                    SwitchRow("Pin bar", isOn: watch(\.pinBar, g))
                    SwitchRow("Strong close", isOn: watch(\.strongClose, g))
                    ChoiceList(options: ReversalGuard.actions.map { (value: $0.0, label: $0.1) }, selection: watch(\.action, g))
                    if g.action == "take_partial" { NumberRow(label: "Close, percent", value: g.part * 100) { v in change { $0.guardRule?.part = v / 100 } } }
                }
            }
        }
    }

    // MARK: - changes

    private func whole(_ v: Double) -> Int { Int(min(max(v, 0), 999).rounded()) }
    private func change(_ work: (inout ChannelRules) -> Void) {
        guard var next = rules else { return }
        work(&next)
        problem = nil; note = nil
        rules = next
    }
    private func at(_ i: Int, _ work: (inout TakeProfitStep) -> Void) {
        change { r in
            var plan = r.plan
            guard plan.indices.contains(i) else { return }
            work(&plan[i])
            r.plan = plan
        }
    }
    private func bind<V>(_ path: WritableKeyPath<ChannelRules, V>, _ now: ChannelRules) -> Binding<V> {
        Binding(get: { now[keyPath: path] }, set: { v in change { $0[keyPath: path] = v } })
    }
    private func watch<V>(_ path: WritableKeyPath<ReversalGuard, V>, _ now: ReversalGuard) -> Binding<V> {
        Binding(get: { now[keyPath: path] }, set: { v in change { r in var g = now; g[keyPath: path] = v; r.guardRule = g } })
    }

    private func load() async {
        guard rules == nil else { return }
        guard let client = model.client else { problem = "Connect an MT5 account first."; return }
        do {
            let read = try await client.channelRules(channel.id)
            owner = client; saved = read; rules = read
        } catch { problem = "The rules did not load. \(model.describe(error))" }
    }

    private func save(_ next: ChannelRules) {
        guard let client = owner, model.client === client else { problem = "The account changed. Close this and open it again."; return }
        busy = true; problem = nil; note = nil
        Task {
            do {
                let kept = try await client.saveChannelRules(next, id: channel.id)
                saved = kept; rules = kept
                note = "Saved. New trades from \(channel.name) use these rules."
                await model.refreshSignals()
            } catch { problem = "Not saved. \(model.describe(error))" }
            busy = false
        }
    }
}
