import DeskKit
import SwiftUI

/// Breakeven, trailing, layering, limits and targets on the MT5 account. Off
/// unless the trader turns them on.
struct ManagementView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var edit: TradeManagement?
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false

    var body: some View {
        SettingsPage(page: .management) {
            if let problem { ProblemLine(problem) }
            if let note { Text(note).textRole(.bodyM) }
            if edit != nil {
                sections
                saveBar
                LowAccountCard().setting("management.small")
            } else if model.client == nil {
                Card("Connect an MT5 account", note: "These run on your MT5 account. Paper trades are not managed.") {
                    WideButton("Accounts", .main) { router.open(.accounts) }
                }
            } else if problem == nil {
                ProgressView().frame(maxWidth: .infinity)
            } else {
                WideButton("Try again") { Task { await load() } }
            }
        }
        .task(id: model.client != nil) { if edit == nil { await load() } }
    }

    @ViewBuilder private var sections: some View {
        limits
        checks
        breakeven
        trailing
        layering
        profit
        target
    }

    private var saveBar: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            if let wrong = edit?.problem { ProblemLine(wrong) }
            WideButton(busy ? "Saving\u{2026}" : "Save protections", .main) { save() }
                .disabled(busy || edit?.problem != nil || edit?.edits.isEmpty != false)
        }
    }

    // MARK: - sections

    private var limits: some View {
        Card("Account limits", note: "How much this account may risk at once, and when signals stop for the day. 0 means off.") {
            numbers(TradeManagement.limits)
            SwitchRow("Allow a buy and a sell on one market at once (hedging)", isOn: flag("allow_hedging"))
        }
        .setting("management.limits")
    }

    private var checks: some View {
        Card("Strategy checks", note: "Compares each automatic strategy\u{2019}s live trades with its backtest. When live results fall well below what the backtest showed, the strategy switches to Alert and says why. Off by default.") {
            SwitchRow("Pause strategies that drift from their backtest", isOn: flag("drift_monitor.enabled"))
        }
        .setting("management.checks")
    }

    private var breakeven: some View {
        Card("Auto breakeven", note: "Moves the stop to entry, plus the lock, once a trade is this far ahead. Applies to every market without its own rule.") {
            SwitchRow("Move the stop to breakeven", isOn: flag("default_rules.breakeven.enabled"))
            if on("default_rules.breakeven.enabled") {
                unit("default_rules.breakeven.trigger.unit")
                numbers(TradeManagement.breakeven)
            }
        }
        .setting("management.breakeven")
    }

    private var trailing: some View {
        Card("Trailing stop", note: "Once started, the stop follows price at this distance, in steps. It only ever tightens.") {
            SwitchRow("Trail the stop", isOn: flag("default_rules.trailing.enabled"))
            if on("default_rules.trailing.enabled") {
                unit("default_rules.trailing.activate_after.unit")
                numbers(TradeManagement.trailing)
            }
        }
        .setting("management.trailing")
    }

    private var layering: some View {
        Card("Layering", note: "Adds more trades to a position, one of three ways. Every add is checked against your limits and your own rules.") {
            SwitchRow("Layer into positions", isOn: flag("default_rules.layering.enabled"))
            if on("default_rules.layering.enabled"), let edit {
                ChoiceList(options: TradeManagement.LayerKind.allCases.map { (value: $0, label: $0.label) },
                           selection: Binding(get: { edit.layerKind }, set: { kind in change { $0.chooseLayer(kind) } }))
                Text(edit.layerKind.explanation).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                layerFields(edit)
            }
        }
        .setting("management.layering")
    }

    @ViewBuilder private func layerFields(_ edit: TradeManagement) -> some View {
        switch edit.layerKind {
        case .withTrade:
            layerNumber("Add every (R)", "step_r", 1)
            layerNumber("Most adds", "max_adds", 2)
            SwitchRow("Only after break-even", isOn: Binding(get: { RawJSON.bool(edit.layerMode["require_protected"]) ?? true },
                                                             set: { v in change { $0.setLayer("require_protected", v) } }))
            SwitchRow("Lock profit on every add", isOn: Binding(get: { RawJSON.number(edit.layerMode["lock_r"]) != nil },
                                                                set: { v in change { $0.setLayer("lock_r", v ? (0 as Any) : (NSNull() as Any)) } }))
            if RawJSON.number(edit.layerMode["lock_r"]) != nil { layerNumber("Keep at least (R, 0 = break-even)", "lock_r", 0) }
        case .pips:
            layerNumber("Spacing (pips)", "spacing_pips", 20)
            numberRow("Most layers", "default_rules.layering.count")
        case .levels:
            layerNumber("Least gap between layers (pips)", "min_gap_pips", 10)
            numberRow("Most layers", "default_rules.layering.count")
        }
    }

    private var profit: some View {
        Card("Close all when in profit", note: "Close every open trade once together they are up this much, after swap and commission. 0 means not used; with both set, whichever comes first. Off by default.") {
            SwitchRow("Close all in profit", isOn: flag("close_in_profit.enabled"))
            if on("close_in_profit.enabled") { numbers(TradeManagement.profit) }
        }
        .setting("management.profit")
    }

    private var target: some View {
        Card("Daily target", note: "Bank the day once it is up this much. It counts open profit, and once reached it holds for the rest of the broker day.") {
            SwitchRow("Use a daily target", isOn: flag("daily_target.enabled"))
            if on("daily_target.enabled") {
                ChoiceList(options: [(value: "stop", label: "Stop for today"), (value: "reduce", label: "Trade smaller"), (value: "continue", label: "Carry on")],
                           selection: Binding(get: { edit?.text("daily_target.mode", "stop") ?? "stop" }, set: { v in change { $0.set("daily_target.mode", v) } }))
                SwitchRow("Lock in the target", isOn: flag("daily_target.lock_target"))
                numbers(TradeManagement.target)
            }
        }
        .setting("management.target")
    }

    // MARK: - fields

    private func change(_ edit: (inout TradeManagement) -> Void) {
        guard var next = self.edit else { return }
        edit(&next)
        self.edit = next
        note = nil
    }
    private func on(_ path: String) -> Bool { edit?.isOn(path) ?? false }
    private func flag(_ path: String) -> Binding<Bool> {
        Binding(get: { on(path) }, set: { v in change { $0.set(path, v) } })
    }
    private func numbers(_ list: [ManagedNumber]) -> some View {
        ForEach(list) { n in numberRow(n.label, n.path) }
    }
    private func numberRow(_ label: String, _ path: String) -> some View {
        NumberRow(label: label, value: edit?.number(path) ?? 0) { v in change { $0.set(path, number: v) } }
    }
    private func layerNumber(_ label: String, _ key: String, _ usual: Double) -> some View {
        NumberRow(label: label, value: RawJSON.number(edit?.layerMode[key]) ?? usual) { v in change { $0.setLayer(key, RawJSON.wire(v)) } }
    }
    private func unit(_ path: String) -> some View {
        ChoiceBar(options: [(value: "pips", label: "Pips"), (value: "cash", label: "Money")],
                  selection: Binding(get: { edit?.text(path, "pips") ?? "pips" }, set: { v in change { $0.set(path, v) } }))
    }

    // MARK: - reading and saving

    private func load() async {
        guard let client = model.client else { return }
        do { edit = TradeManagement(settings: try await client.settings()); problem = nil } catch { problem = model.describe(error) }
    }

    private func save() {
        guard let mine = edit, let client = model.client else { return }
        busy = true; problem = nil; note = nil
        Task {
            do {
                // Another device may have saved since this page was opened: only what was changed here is changed.
                let next = mine.over(try await client.settings())
                guard model.client === client else { throw TradeProblem("The account changed. Nothing was saved.") }
                edit = TradeManagement(settings: try await client.saveSettings(next.settings))
                note = "Saved."
            } catch { problem = model.describe(error) }
            busy = false
        }
    }
}

/// A number typed on one line. What cannot be read is said, never guessed.
struct NumberRow: View {
    var label: String
    var value: Double
    var set: (Double) -> Void
    @State private var text = ""
    @State private var bad = false
    @FocusState private var typing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(label).textRole(.bodyM)
                Spacer(minLength: Theme.Space.s)
                TextField("0", text: $text)
                    .keys(.decimal)
                    .focused($typing)
                    .multilineTextAlignment(.trailing)
                    .fieldBox()
                    .frame(width: 116)
                    .accessibilityLabel(label)
            }
            .frame(minHeight: Theme.minTap)
            if bad { Text("Use a number, such as 1.5.").textRole(.bodyS).foregroundStyle(Theme.caution) }
        }
        .onAppear { text = Format.volume(value) }
        .onChange(of: value) { _, v in if !typing { text = Format.volume(v) } }
        .onChange(of: text) { _, t in
            guard typing else { return }
            if let v = TypedNumber.read(t) { bad = false; set(v) } else { bad = true }
        }
        .onChange(of: typing) { _, now in if !now { text = Format.volume(value); bad = false } }
    }
}

/// Prop firm limits, and the button that gets out of everything.
struct GuardianView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var guardian: Guardian?
    @State private var presets: [Guardian.Preset] = []
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false
    @State private var confirm = false
    @State private var turningOff: Guardian.Preset?

    var body: some View {
        SettingsPage(page: .guardian) {
            if let problem { ProblemLine(problem) }
            if let note { Text(note).textRole(.bodyM) }
            if model.client == nil {
                Card("Connect an MT5 account", note: "The Guardian watches your MT5 account. A paper account has its own limits, set when you make it.") {
                    WideButton("Accounts", .main) { router.open(.accounts) }
                }
            } else {
                limits
                close
            }
        }
        .task(id: model.client != nil) {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: 15_000_000_000)
            }
        }
        .confirmationDialog("Close everything?", isPresented: $confirm, titleVisibility: .visible) {
            Button("Close everything", role: .destructive) { closeAll() }
            Button("Keep them open", role: .cancel) {}
        } message: {
            Text("Every open trade closes at the market price now, whatever its profit or loss. Waiting orders are cancelled and trading is disarmed. This cannot be undone.")
        }
        .confirmationDialog("Turn the Guardian off?", isPresented: Binding(get: { turningOff != nil }, set: { if !$0 { turningOff = nil } }),
                            titleVisibility: .visible, presenting: turningOff) { preset in
            Button("Turn it off", role: .destructive) { save(preset) }
            Button("Keep it on", role: .cancel) {}
        } message: { _ in Text("Orders that would break your firm\u{2019}s limits are no longer refused.") }
    }

    private var limits: some View {
        Card("Prop firm limits", note: "Refuses orders that would break your firm\u{2019}s limits. Off unless you pick a firm.") {
            if let g = guardian {
                Text(g.isOn ? "\(g.name): \(g.words)" : "Off. Pick your firm to turn it on.").textRole(.titleM)
                if g.isOn {
                    Text(g.summary).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    KeyValueRow(key: "Daily loss used", value: used(g, "daily_loss_used_pct", "daily_buffer_cash"))
                    KeyValueRow(key: "Total drawdown used", value: used(g, "total_dd_used_pct", "total_buffer_cash"))
                    ForEach(g.reasons, id: \.self) { ProblemLine($0) }
                }
                ForEach(presets) { preset in
                    let chosen = preset.name == g.name
                    Button {
                        if preset.name == "Off" && g.isOn { turningOff = preset } else { save(preset) }
                    } label: {
                        HStack {
                            Text(chosen ? "\u{2713} \(preset.name)" : preset.name).textRole(.bodyL).foregroundStyle(Theme.text)
                            Spacer()
                        }
                        .frame(minHeight: Theme.minTap)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(busy || chosen)
                    .accessibilityAddTraits(chosen ? .isSelected : [])
                }
            } else if problem == nil { ProgressView() }
        }
        .setting("guardian.limits")
    }

    private func used(_ g: Guardian, _ percent: String, _ left: String) -> String {
        "\(Format.number(g.number(percent)))%, \(Format.number(g.number(left))) \(model.engineState?.currency ?? "") left"
    }

    private var close: some View {
        Card("Close everything", note: "Closes every trade at the market, cancels every waiting order and disarms. For when you need out now.") {
            WideButton("Close everything\u{2026}", .danger) { confirm = true }.disabled(busy || !model.engineConnected)
        }
        .setting("guardian.close")
    }

    private func load() async {
        guard let client = model.client else { return }
        do {
            if presets.isEmpty { presets = try await client.guardianPresets() }
            guardian = try await client.guardian()
            if !busy { problem = nil }
        } catch { if guardian == nil { problem = model.describe(error) } }
    }

    private func save(_ preset: Guardian.Preset) {
        guard let client = model.client else { return }
        busy = true; note = nil; problem = nil
        Task {
            do {
                try await client.saveGuardian(preset.rules)
                await load()
                note = preset.name == "Off" ? "The Guardian is off." : "\(preset.name) limits are on. Orders that would break them are refused."
            } catch { problem = model.describe(error) }
            busy = false
        }
    }

    private func closeAll() {
        guard model.client != nil else { return }
        busy = true; note = nil; problem = nil
        Task {
            let result = await model.closeEverything()
            if result.done { note = result.words } else { problem = result.words }
            busy = false
        }
    }
}
