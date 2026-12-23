import DeskKit
import SwiftUI

/// How near each strategy is, and a set-up an alert found, waiting for the trader.
struct StrategyWatchCard: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var charts: ChartDesk
    @EnvironmentObject private var router: Router
    private struct Asked { var row: WatchedStrategy; var alert: String; var account: AccountKey }
    @State private var rows: [WatchedStrategy] = []
    @State private var asked: Asked?
    @State private var busy = false
    @State private var note: String?
    @State private var problem: String?

    var body: some View {
        VStack(spacing: 0) {
            if !rows.isEmpty || note != nil || problem != nil {
                Card("Watching now", note: "How near each strategy is to a trade.") {
                    if let note { NoteRow(text: note) { self.note = nil } }
                    if let problem { ProblemLine(problem) }
                    ForEach(rows) { row in line(row) }
                }
            }
        }
        .task(id: model.account?.text ?? "") {
            rows = []; note = nil; problem = nil
            while !Task.isCancelled { await read(); try? await Task.sleep(nanoseconds: 5_000_000_000) }
        }
        .confirmationDialog("Place this trade?", isPresented: Binding(get: { asked != nil }, set: { if !$0 { asked = nil } }), titleVisibility: .visible, presenting: asked) { a in
            Button("Place trade") { place(a) }
            Button("Not now", role: .cancel) {}
        } message: { a in Text("\(a.row.name) on \(marketName(model.markets.label(a.row.symbol))). \(a.row.line)") }
    }

    private func line(_ row: WatchedStrategy) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Button { router.open(market: row.symbol) } label: {
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text("\(row.name), \(marketName(model.markets.label(row.symbol)))").textRole(.titleS)
                        Spacer()
                        Text(row.stateWords).textRole(.labelL)
                    }
                    if !row.line.isEmpty { Text(row.line).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                    if row.state != "off" { ProgressView(value: row.nearness).accessibilityLabel("How near").accessibilityValue("\(Int(row.nearness * 100)) percent") }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens its chart")
            if row.alert != nil, model.onPaper { Text("This is for your MT5 account. Switch to it to place the trade.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            if let alert = row.alert, !model.onPaper {
                HStack(spacing: Theme.Space.s) {
                    WideButton("Dismiss") { dismiss(alert) }.disabled(busy)
                    WideButton(charts.oneClick(model.account) ? "Place trade" : "Place trade\u{2026}", .main) {
                        guard let account = model.account else { return }
                        let a = Asked(row: row, alert: alert, account: account)
                        if charts.oneClick(account) { place(a) } else { asked = a }
                    }
                    .disabled(busy || model.tradingLocked != nil)
                }
            }
        }
        .padding(.vertical, Theme.Space.xs)
    }

    private func read() async {
        guard let client = model.client else { return }
        // An older engine has no such page: then nothing is shown.
        if let now = try? await client.strategyWatch(), model.client === client { rows = now }
    }

    private func place(_ a: Asked) {
        guard !busy else { return }
        guard a.account == model.account, let client = model.client else { problem = "The account changed. Nothing was sent."; return }
        busy = true; note = nil; problem = nil
        Task {
            do {
                let result = try await client.placeStrategyAlert(a.alert)
                if result.ok { note = "Placed: \(a.row.name) on \(marketName(model.markets.label(a.row.symbol)))." }
                else { problem = "The broker refused it: \(result.error.isEmpty ? "no reason given" : result.error)" }
            } catch let e as DeskError where !TradeWords.outcomeUnknown(e) {
                problem = "Nothing was placed. \(TradeWords.problem(e))"
            } catch { problem = "The answer was lost, so this trade may or may not be in. Check Trades before trying again." }
            await model.refresh()
            await read()
            busy = false
        }
    }

    private func dismiss(_ alert: String) {
        guard !busy, let client = model.client else { return }
        busy = true; problem = nil
        Task {
            do { note = try await client.dismissStrategyAlert(alert) ? "Dismissed." : "It was already gone." } catch { problem = model.describe(error) }
            await read()
            busy = false
        }
    }
}

/// Lets a strategy use the broker's smallest lot below a set equity.
struct LowAccountCard: View {
    @EnvironmentObject private var model: AppModel
    @State private var all: LowAccountOverrides?
    @State private var problem: String?
    @State private var busy = false
    @State private var turningOn: LowAccountOverrides.Row?

    private var account: MobileAccount? { model.engineState.map { MobileAccount($0) } }

    var body: some View {
        Card("Small account override", note: "Lets a strategy use the broker\u{2019}s smallest lot when the account is below the amount set for it. It does not switch strategies on or off.") {
            if let problem {
                ProblemLine(problem)
                WideButton("Read it again") { Task { await read() } }.disabled(busy)
            }
            if let all {
                if all.rows.isEmpty { Text("No strategy has this choice yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                ForEach(all.rows) { row in
                    SwitchRow(row.name, note: "Below \(row.below). \(row.status(account: account?.currency ?? ""))",
                              isOn: Binding(get: { row.on }, set: { if $0 { turningOn = row } else { save(row, false) } }))
                        .disabled(busy || problem != nil)
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .task(id: model.account?.text ?? "") {
            all = nil; problem = nil
            while !Task.isCancelled { if !busy { await read() }; try? await Task.sleep(nanoseconds: 10_000_000_000) }
        }
        .confirmationDialog("Turn on the small account override?", isPresented: Binding(get: { turningOn != nil }, set: { if !$0 { turningOn = nil } }), titleVisibility: .visible, presenting: turningOn) { row in
            Button("Turn it on", role: .destructive) { save(row, true) }
            Button("Keep it off", role: .cancel) {}
        } message: { row in Text(row.warning) }
    }

    private func take(_ next: LowAccountOverrides) {
        guard let account, next.isFor(account) else { all = nil; problem = "The account changed. Read it again before you change anything."; return }
        all = next; problem = nil
    }
    private func read() async {
        guard let client = model.client else { return }
        do { let next = try await client.lowAccountOverrides(); if model.client === client { take(next) } }
        catch let e as DeskError where e.status == 404 { problem = "Update the engine to use this." }
        catch { if !Task.isCancelled { problem = "This could not be read. \(model.describe(error))" } }
    }
    private func save(_ row: LowAccountOverrides.Row, _ on: Bool) {
        guard !busy, let client = model.client, let account else { return }
        busy = true
        Task {
            do { take(try await client.setLowAccountOverride(try LowAccountOverrides.body(account, row, on: on))) }
            catch { problem = "It is not certain that this was saved. Read it again to check. \(model.describe(error))" }
            busy = false
        }
    }
}
