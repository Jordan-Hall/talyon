import DeskKit
import SwiftUI

/// What the engine works out from the closed trades of the MT5 account.
struct InsightCards: View {
    @EnvironmentObject private var model: AppModel
    var days: Int
    @State private var run: Excursion?
    @State private var map: ResultMap?
    @State private var fills: [FillQuality] = []
    @State private var problem: String?
    @State private var loading = false

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            if model.client != nil, !model.onPaper {
                if loading { ProgressView("Working out more\u{2026}").frame(maxWidth: .infinity) }
                if let problem { ProblemLine(problem) }
                if let run, run.trades > 0 {
                    Card("How far trades ran", note: "Measured on \(run.trades) closed trade\(run.trades == 1 ? "" : "s"). 1R is the money at risk when a trade opened.") {
                        KeyValueRow(key: "Went against you, on average", value: "\(Format.number(run.against))R")
                        KeyValueRow(key: "Went your way, on average", value: "\(Format.number(run.best))R")
                        KeyValueRow(key: "Of that move you kept", value: "\(Format.number(run.captured, digits: 0))%")
                        KeyValueRow(key: "Winners left behind", value: "\(Format.number(run.left, digits: 1)) pips")
                    }
                }
                if let map {
                    cells("By session", map.sessions)
                    cells("By weekday", map.days)
                    cells("By hour (UTC)", map.hours, note: map.losingWords)
                }
                if !fills.isEmpty {
                    Card("How well orders are filled", note: "Slippage is the difference between the price asked for and the price given.") {
                        ForEach(fills) { f in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(f.id).textRole(.titleS)
                                ForEach(f.lines, id: \.self) { Text($0).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                                Text("In total \(Format.number(f.slipCash)) \(model.state?.currency ?? "")").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                            }
                        }
                    }
                }
            }
        }
        .task(id: "\(days)|\(model.account?.text ?? "")|\(model.client != nil)") { await read() }
    }

    @ViewBuilder private func cells(_ title: String, _ list: [ResultCell], note: String? = nil) -> some View {
        if !list.isEmpty {
            Card(title, note: note) {
                ForEach(list) { c in KeyValueRow(key: "\(c.id)\n\(c.words)", value: Format.money(c.net, currency: model.state?.currency ?? "")) }
            }
        }
    }

    private func read() async {
        run = nil; map = nil; fills = []; problem = nil
        guard let client = model.client, !model.onPaper else { return }
        loading = true
        defer { loading = false }
        do {
            let a = try await client.excursion(days: days), b = try await client.resultMap(days: days), c = try await client.fillQuality()
            guard model.client === client, !Task.isCancelled else { return }
            run = a; map = b; fills = c
        } catch let e as DeskError where e.status == 404 { return }
        catch { if !Task.isCancelled { problem = "The extra results could not be read. \(model.describe(error))" } }
    }
}

/// Each watched market on five timeframes, as the engine reads them.
struct ScanView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    var symbols: [String]
    @State private var found: [ScanCell]?
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            List {
                if let problem { ProblemLine(problem) }
                if let found {
                    if found.isEmpty { Text("The engine has no candles for these markets yet.").textRole(.bodyM) }
                    ForEach(names(found), id: \.self) { name in
                        Section {
                            ForEach(found.filter { $0.symbol == name }) { c in
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack { Text(c.timeframe).textRole(.titleS); Spacer(); Text(c.lean).textRole(.labelL) }
                                    if !c.summary.isEmpty { Text(c.summary).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                                }
                            }
                            Button("Open its chart") { dismiss(); router.open(market: name) }.frame(minHeight: Theme.minTap)
                        } header: { Text(marketName(model.markets.label(name))) }
                    }
                } else if problem == nil { ProgressView("Reading the markets\u{2026}").frame(maxWidth: .infinity) }
            }
            .navigationTitle("Market scan")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .task { await read() }
    }

    private func names(_ cells: [ScanCell]) -> [String] {
        var out: [String] = []
        for c in cells where !out.contains(c.symbol) { out.append(c.symbol) }
        return out
    }
    private func read() async {
        guard let client = model.client else { problem = "Connect an MT5 account first. Its engine does the scan."; return }
        do { found = try await client.scan(symbols) } catch { if !Task.isCancelled { problem = model.describe(error) } }
    }
}
