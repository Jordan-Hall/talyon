import DeskKit
import SwiftUI

/// Price alerts. The brand's server watches them, so they work with the app closed.
struct AlertsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var alerts: [PriceAlert]?
    @State private var problem: String?
    @State private var busy = false
    @State private var adding = false
    @State private var removing: PriceAlert?
    @State private var drawn: [SmartAlert] = []
    @State private var dropping: SmartAlert?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if !hub.signedIn {
                    Card("Sign in first", note: "\(hub.brandName) watches your price alerts, so they work with the app closed.") {
                        WideButton("Sign in", .main) { router.open(.profile) }
                    }
                } else {
                    WideButton("New price alert", .main) { adding = true }
                    if let problem { ProblemLine(problem) }
                    if let alerts {
                        if alerts.isEmpty { EmptyCard(title: "No price alerts", message: "Add one to be told when a market reaches a price.") }
                        ForEach(alerts) { row($0) }
                    } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
                }
                if !model.onPaper, model.client != nil { onDrawings }
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .refreshable { await load(); await loadDrawn() }
        .task(id: hub.signedIn) { await load() }
        .task(id: "\(model.accountName)|\(model.connected)") { await loadDrawn() }
        .confirmationDialog("Remove this alert?", isPresented: Binding(get: { dropping != nil }, set: { if !$0 { dropping = nil } }),
                            titleVisibility: .visible, presenting: dropping) { a in
            Button("Remove", role: .destructive) { changeDrawn { try await $0.deleteSmartAlert(a.id) } }
            Button("Keep it", role: .cancel) {}
        } message: { _ in Text("Your drawing stays on the chart.") }
        .sheet(isPresented: $adding) { AlertForm(markets: markets) { body in await send { try await $0.saveMemberAlertJSON(id: nil, payload: body) } }.sheetRoom() }
        .confirmationDialog("Remove this alert?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { a in
            Button("Remove", role: .destructive) { Task { _ = await send { try await $0.deleteMemberAlertJSON(id: a.id) } } }
            Button("Keep it", role: .cancel) {}
        } message: { a in Text(a.words) }
    }

    /// Alerts on drawings, watched by the MT5 account's engine.
    @ViewBuilder private var onDrawings: some View {
        Card("On your drawings", note: "Choose a line, level or zone on a chart and press Alert me. These work while this app\u{2019}s MT5 connection is running.") {
            if drawn.isEmpty { Text("None yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
        }
        ForEach(drawn) { a in
            let now = Int64(Date().timeIntervalSince1970)
            Card {
                VStack(alignment: .leading, spacing: 2) {
                    Text(a.words(digits: model.state?.specs[a.symbol]?.digits ?? 2)).textRole(.titleM)
                    Text(a.status(now: now)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                HStack(spacing: Theme.Space.s) {
                    if !a.over(now: now) { WideButton(a.paused ? "Watch again" : "Pause") { changeDrawn { try await $0.saveSmartAlert(a, paused: !a.paused) } } }
                    WideButton("Remove\u{2026}", .danger) { dropping = a }
                }
                .disabled(busy)
            }
        }
    }

    private func loadDrawn() async {
        guard !model.onPaper, let client = model.client else { drawn = []; return }
        if let read = try? await client.smartAlerts() { drawn = read }
    }

    private func changeDrawn(_ run: @escaping (DeskClient) async throws -> Void) {
        guard let client = model.client else { return }
        busy = true
        Task {
            do { try await run(client); problem = nil } catch { problem = model.describe(error) }
            await loadDrawn()
            busy = false
        }
    }

    private var markets: [String] {
        let live = model.markets.offer(model.state?.specs.keys.sorted() ?? []).map { model.markets.label($0) }
        return live.isEmpty ? MarketsView.usual : live
    }

    private func row(_ a: PriceAlert) -> some View {
        Card {
            VStack(alignment: .leading, spacing: 2) {
                Text(a.words).textRole(.titleM)
                Text(a.status).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                if !a.note.isEmpty { Text(a.note).textRole(.bodyM) }
            }
            HStack(spacing: Theme.Space.s) {
                WideButton(a.paused ? "Resume" : "Pause") {
                    guard let body = try? a.body(paused: !a.paused) else { return }
                    Task { _ = await send { try await $0.saveMemberAlertJSON(id: a.id, payload: body) } }
                }
                WideButton("Remove\u{2026}", .danger) { removing = a }
            }
            .disabled(busy)
        }
    }

    private func load() async {
        guard hub.signedIn, let client = hub.client else { return }
        do { alerts = try PriceAlert.list(try await client.memberAlertsJSON()); problem = nil } catch { problem = model.describe(error) }
    }

    /// Returns the problem.
    private func send(_ run: (HubClient) async throws -> Data) async -> String? {
        guard let client = hub.client else { return "Sign in first." }
        busy = true
        defer { busy = false }
        do { _ = try await run(client); await load(); return nil } catch {
            let words = model.describe(error)
            problem = words
            return words
        }
    }
}

struct AlertForm: View {
    @Environment(\.dismiss) private var dismiss
    var markets: [String]
    var save: (Data) async -> String?
    @State private var market = ""
    @State private var kind = "cross"
    @State private var level = ""
    @State private var every = false
    @State private var note = ""
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Market", selection: $market) { ForEach(markets, id: \.self) { Text(marketName($0)).tag($0) } }
                    Picker("When the price", selection: $kind) {
                        Text("Crosses").tag("cross")
                        Text("Is at or above").tag("above")
                        Text("Is at or below").tag("below")
                    }
                    LabeledContent("Price") { TextField("Price", text: $level).keys(.decimal).multilineTextAlignment(.trailing) }
                        .frame(minHeight: Theme.minTap)
                    Toggle("Every time, not just once", isOn: $every).frame(minHeight: Theme.minTap)
                    TextField("Note, if you want one", text: $note).frame(minHeight: Theme.minTap)
                }
                Section {
                    WideButton(busy ? "Saving\u{2026}" : "Add the alert", .main) { add() }.disabled(busy)
                    if let problem { ProblemLine(problem) }
                }
            }
            .navigationTitle("New price alert")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            .onAppear { if market.isEmpty { market = markets.first ?? "XAUUSD" } }
        }
    }

    private func add() {
        guard let price = TypedNumber.read(level), price > 0 else { problem = "Enter the price as a number."; return }
        do {
            let body = try PriceAlert.new(symbol: market, kind: kind, level: price, everyTime: every, note: note)
            busy = true
            Task {
                problem = await save(body)
                busy = false
                if problem == nil { dismiss() }
            }
        } catch { problem = error.localizedDescription }
    }
}
