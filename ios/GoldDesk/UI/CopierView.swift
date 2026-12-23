import DeskKit
import SwiftUI

/// Who would copy this account's trades, and how big. The engine keeps these
/// rules and works out each trade; it does not place them on other accounts.
struct CopierView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var rules: [CopyRule] = []
    @State private var kept: [CopyRule]?
    @State private var plans: [CopyPlan]?
    @State private var ticket: Int64?
    @State private var money = 0.0
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false
    @State private var removing: CopyRule?

    private var changed: Bool { kept != nil && kept != rules }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                ProblemLine("Trades are not copied yet. You can set the rules and see what each account would get, but nothing is placed on the other accounts.")
                if model.onPaper || model.client == nil {
                    EmptyCard(title: model.onPaper ? "This is for your MT5 account" : "No MT5 account is connected",
                              message: "The copier\u{2019}s rules are kept by the engine that trades your MT5 account.")
                    WideButton("Choose an account", .main) { router.open(.accounts) }
                } else if kept == nil {
                    if let problem { ProblemLine(problem); WideButton("Try again") { Task { await load() } } } else { ProgressView().frame(maxWidth: .infinity) }
                } else { form }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hidesKeyboardOnScroll()
        .background(Theme.background)
        .task(id: "\(model.account?.text ?? "")|\(model.connected)") { rules = []; kept = nil; plans = nil; await load() }
        .confirmationDialog("Remove \(removing?.account ?? "")?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { r in
            Button("Remove", role: .destructive) { rules.removeAll { $0.id == r.id } }
            Button("Keep it", role: .cancel) {}
        } message: { _ in Text("It is gone once you save.") }
    }

    @ViewBuilder private var form: some View {
        if rules.isEmpty { EmptyCard(title: "No accounts yet", message: "Add an account that would follow this one, then choose how big its trades would be.") }
        ForEach($rules) { $rule in card($rule) }
        WideButton("Add an account") { rules.append(CopyRule(account: "")); note = nil }
        if let problem { ProblemLine(problem) }
        if let note { Text(note).textRole(.titleS) }
        if changed {
            WideButton(busy ? "Saving\u{2026}" : "Save the rules", .main) { Task { await save() } }.disabled(busy)
            WideButton("Undo my changes") { rules = kept ?? []; problem = nil }
        }
        preview
    }

    private func card(_ rule: Binding<CopyRule>) -> some View {
        Card {
            TextField("MT5 login or a name", text: rule.account).asTyped().autocorrectionDisabled().fieldBox()
            SwitchRow("Follows this account", isOn: rule.on)
            Text("How big").textRole(.titleS)
            Chips(options: CopySize.allCases.map { (value: $0, label: $0.label) }, picked: { $0 == rule.wrappedValue.size }) { pick in
                if pick.takesNumber, pick != rule.wrappedValue.size { rule.wrappedValue.amount = pick.usual }
                rule.wrappedValue.size = pick
            }
            Text(rule.wrappedValue.size.words).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            if rule.wrappedValue.size.takesNumber {
                NumberRow(label: rule.wrappedValue.size == .fixed ? "Lots" : "Times", value: rule.wrappedValue.amount) { rule.wrappedValue.amount = $0 }
            }
            SwitchRow("Copy the stop and target", note: "Only when the first trade has them. None is added.", isOn: rule.copyStops)
            SwitchRow("Trade the other way round", note: "A buy becomes a sell, and the stop and target swap.", isOn: rule.invert)
            NumberRow(label: "Skip it when the price has moved more than, pips", value: rule.wrappedValue.slippage) { rule.wrappedValue.slippage = $0 }
            WideButton("Remove", .danger) { removing = rule.wrappedValue }
        }
    }

    @ViewBuilder private var preview: some View {
        let open = model.state?.positions ?? []
        Card("What each account would get", note: "Worked out from your saved rules for one of your open trades. Nothing is placed.") {
            if open.isEmpty { Text("You have no open trade to try it on.").textRole(.bodyM) } else {
                ChoiceList(options: open.map { (value: $0.ticket, label: "\(Format.directionTag($0.side)) \(Format.volume($0.volume)) \(marketName(model.markets.label($0.symbol)))") },
                           selection: Binding(get: { ticket ?? open[0].ticket }, set: { ticket = $0; plans = nil }))
                NumberRow(label: "Money in the other account, 0 for the same as this one", value: money) { money = $0; plans = nil }
                WideButton(changed ? "Save the rules first" : "Work it out") { Task { await work(open.first { $0.ticket == ticket } ?? open[0]) } }.disabled(changed || busy || rules.isEmpty)
                if let plans {
                    ForEach(plans) { p in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(p.account).textRole(.titleS)
                            Text((p.ok ? "" : "\u{2715} ") + p.words).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
    }

    private func load() async {
        guard !model.onPaper, let client = model.client else { return }
        do { rules = try await client.copyRules(); kept = rules; problem = nil } catch { if !Task.isCancelled { problem = model.describe(error) } }
    }
    private func save() async {
        if let why = CopyRule.problem(rules) { problem = why; return }
        guard let client = model.client else { return }
        busy = true; defer { busy = false }
        let sent = rules
        do { try await client.saveCopyRules(sent); kept = sent; problem = nil; plans = nil; note = "\u{2713} Saved" } catch { problem = model.describe(error) }
    }
    private func work(_ p: CorePosition) async {
        guard let client = model.client, let state = model.state else { return }
        busy = true; defer { busy = false }
        do { plans = try await client.copyPreview(p, spec: state.specs[p.symbol], equity: state.equity, followerEquity: money); problem = nil } catch { problem = model.describe(error) }
    }
}
