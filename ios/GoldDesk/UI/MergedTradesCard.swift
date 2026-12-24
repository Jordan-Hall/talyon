import DeskKit
import SwiftUI

extension AppModel {
    /// One change per ticket, and to nothing else. It stops at a lost answer.
    func changeGroup(_ trades: [ManagedTrade], _ action: GroupAction, on reviewed: AccountKey) async -> GroupResult {
        var out = GroupResult()
        for t in trades {
            guard let operation = action.operation(t, spec: state?.specs[t.symbol]) else { out.skipped += 1; continue }
            switch await changeTrade(t, operation, on: reviewed) {
            case .done: out.done += 1
            case let .refused(why): out.refused.append("trade \(t.ticket), \(why)")
            case .unsure: out.unsure = t.ticket; await refresh(); return out
            }
        }
        await refresh()
        return out
    }
}

/// Trades the trader merged, each group shown as one, and the way to merge more.
struct MergedTradesCard: View {
    @EnvironmentObject private var model: AppModel
    /// What was asked, with the trades and account it was asked about.
    private struct Asked { var group: MergedTrade; var action: GroupAction; var account: AccountKey }
    @State private var picking = false
    @State private var picked: Set<Int64> = []
    @State private var asked: Asked?
    @State private var editing: Int64?
    @State private var stop = ""
    @State private var target = ""
    @State private var busy = false
    @State private var note: String?

    var body: some View {
        if let state = model.state, model.client != nil, !model.onPaper {
            let groups = MergedTrade.list(state), open = MergedTrade.every(state)
            if let note { NoteRow(text: note) { self.note = nil } }
            ForEach(groups) { group($0, state) }
            if picking { picker(open, groups) } else if MergedTrade.possible(open) {
                WideButton("Merge trades\u{2026}") { picked = []; picking = true }.disabled(busy)
            }
        }
    }

    private func group(_ g: MergedTrade, _ state: CoreState) -> some View {
        let spec = state.specs[g.symbol], digits = spec?.digits ?? 2
        let locked = model.tradingLocked != nil || busy
        return Card {
            HStack(alignment: .firstTextBaseline) {
                Text("\(Format.directionTag(g.buy ? "buy" : "sell")) \(marketName(model.markets.label(g.symbol)))").textRole(.titleM)
                Spacer()
                Text(Format.money(g.net, currency: state.currency)).textRole(.titleM)
            }
            Text("Merged: \(g.sizeWords)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            KeyValueRow(key: "Average entry", value: g.averageEntry.map { Format.price($0, digits: digits) } ?? "None filled")
            KeyValueRow(key: "Stop", value: g.shared({ $0.sl }, digits: digits))
            KeyValueRow(key: "Target", value: g.shared({ $0.tp }, digits: digits))
            if editing == g.id { levels(g) } else {
                HStack(spacing: Theme.Space.s) {
                    WideButton("Breakeven\u{2026}") { ask(g, .breakeven) }.disabled(locked || GroupAction.breakeven.reach(g.trades, spec: spec) == 0)
                    WideButton("Close half\u{2026}") { ask(g, .half) }.disabled(locked || GroupAction.half.reach(g.trades, spec: spec) == 0)
                }
                HStack(spacing: Theme.Space.s) {
                    WideButton("Stop and target") { stop = ""; target = ""; editing = g.id }.disabled(locked)
                    WideButton("Split") { act("Split. Each trade is on its own again.") { try await $0.splitTrades(g.tickets) } }.disabled(busy)
                }
                WideButton("Close all \(g.trades.count)\u{2026}", .danger) { ask(g, .close) }.disabled(locked)
            }
        }
        .confirmationDialog(asked.map { $0.action.words($0.action.reach($0.group.trades, spec: spec)) + "?" } ?? "",
                            isPresented: Binding(get: { asked?.group.id == g.id }, set: { if !$0 { asked = nil } }), titleVisibility: .visible, presenting: asked) { a in
            Button(a.action.words(a.action.reach(a.group.trades, spec: spec)), role: a.action == .close ? .destructive : nil) { send(a) }
            Button("Leave them", role: .cancel) {}
        } message: { a in Text("Trades \(a.group.tickets.map { String($0) }.joined(separator: ", ")). Nothing else is touched.") }
    }

    @ViewBuilder private func levels(_ g: MergedTrade) -> some View {
        // An empty box is “leave it”, never 0, which would mean “take it off”.
        let s = stop.isEmpty ? nil : TypedNumber.read(stop), t = target.isEmpty ? nil : TypedNumber.read(target)
        let bad = (!stop.isEmpty && (s ?? 0) <= 0) || (!target.isEmpty && (t ?? 0) <= 0)
        TextField("Stop. Leave empty to keep each one", text: $stop).keys(.decimal).fieldBox()
        TextField("Target. Leave empty to keep each one", text: $target).keys(.decimal).fieldBox()
        if bad { ProblemLine("Use prices above 0.") }
        HStack(spacing: Theme.Space.s) {
            WideButton("Cancel") { editing = nil }
            WideButton("Review\u{2026}", .main) { ask(g, .levels(stop: s, target: t)) }.disabled(bad || (s == nil && t == nil) || model.tradingLocked != nil || busy)
        }
    }

    private func picker(_ open: [ManagedTrade], _ groups: [MergedTrade]) -> some View {
        let chosen = open.filter { picked.contains($0.ticket) }
        let problem = MergedTrade.problem(chosen)
        return Card("Merge into one trade", note: "Same market, same direction. Your broker keeps them as separate tickets, and each channel still manages its own.") {
            ForEach(open) { t in
                let fits = chosen.first.map { $0.symbol == t.symbol && $0.buy == t.buy } ?? true
                SwitchRow("\(Format.directionTag(t.direction)) \(Format.volume(t.volume)) \(marketName(model.markets.label(t.symbol))) at \(Format.price(t.entry, digits: model.state?.specs[t.symbol]?.digits ?? 2))",
                          note: t.pending ? "Waiting. Trade \(t.ticket)" : "Trade \(t.ticket)",
                          isOn: Binding(get: { picked.contains(t.ticket) }, set: { if $0 { _ = picked.insert(t.ticket) } else { _ = picked.remove(t.ticket) } }))
                    .disabled(busy || !fits)
            }
            if let problem, !chosen.isEmpty { Text(problem).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            HStack(spacing: Theme.Space.s) {
                WideButton("Cancel") { picking = false }
                WideButton("Merge", .main) {
                    let tickets = MergedTrade.tickets(chosen, groups: groups)
                    act("\(tickets.count) trades now act as one. Nothing changed at your broker.") { try await $0.mergeTrades(tickets); picking = false }
                }
                .disabled(busy || problem != nil)
            }
        }
    }

    private func ask(_ g: MergedTrade, _ action: GroupAction) {
        guard let account = model.account else { return }
        note = nil
        asked = Asked(group: g, action: action, account: account)
    }

    private func send(_ a: Asked) {
        guard !busy else { return }
        busy = true
        Task {
            let result = await model.changeGroup(a.group.trades, a.action, on: a.account)
            note = result.words(of: a.group.trades.count)
            editing = nil
            busy = false
        }
    }

    private func act(_ done: String, _ work: @escaping @MainActor (DeskClient) async throws -> Void) {
        guard !busy, let client = model.client else { return }
        busy = true; note = nil
        Task {
            do { try await work(client); note = done; await model.refresh() } catch { note = model.describe(error) }
            busy = false
        }
    }
}

/// Cancels a waiting order by itself: when the price gets somewhere first, or at a time.
struct OrderGuardsCard: View {
    @EnvironmentObject private var model: AppModel
    var orders: [CoreOrder]
    @State private var guards: [OrderGuard] = []
    @State private var ticket: Int64 = 0
    @State private var price = ""
    @State private var timed = false
    @State private var until = Date().addingTimeInterval(4 * 3600)
    @State private var note: String?
    @State private var busy = false

    var body: some View {
        if model.client != nil, !model.onPaper, !orders.isEmpty {
            Card("Cancel a waiting order by itself", note: "When the price gets somewhere first, or at a time you choose. The app\u{2019}s engine has to be running for that.") {
                if let note { Text(note).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                ForEach(orders, id: \.ticket) { o in
                    if let g = guards.first(where: { $0.ticket == o.ticket }) {
                        HStack {
                            Text("\(name(o))\n\(words(g, o))").textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: Theme.Space.s)
                            Button("Remove") { act("Removed. The order stays until you cancel it.") { try await $0.removeOrderGuard(o.ticket) } }.frame(minHeight: Theme.minTap).disabled(busy)
                        }
                    }
                }
                Picker("Order", selection: $ticket) {
                    Text("Choose").tag(Int64(0))
                    ForEach(orders, id: \.ticket) { Text(name($0)).tag($0.ticket) }
                }
                .frame(minHeight: Theme.minTap)
                if let order = orders.first(where: { $0.ticket == ticket }) { form(order) }
            }
            .task(id: orders.map(\.ticket)) { await read() }
        }
    }

    @ViewBuilder private func form(_ order: CoreOrder) -> some View {
        let t = ManagedTrade(order: order), quote = model.quotes[order.symbol]
        let typed = price.isEmpty ? nil : TypedNumber.read(price), untilMs = timed ? Int64(until.timeIntervalSince1970 * 1000) : nil
        let problem = !price.isEmpty && typed == nil ? "Use a price above 0." : OrderGuard.problem(t, price: typed, untilMs: untilMs, nowMs: AppModel.nowMs(), bid: quote?.bid, ask: quote?.ask)
        TextField(t.buy ? "Cancel if the price rises to" : "Cancel if the price falls to", text: $price).keys(.decimal).fieldBox()
        SwitchRow("Cancel at a time", isOn: Binding(get: { timed }, set: { if $0 { until = Date().addingTimeInterval(4 * 3600) }; timed = $0 }))
        if timed { DatePicker("Cancel at", selection: $until, in: Date()...).frame(minHeight: Theme.minTap) }
        if let problem, !price.isEmpty || timed { ProblemLine(problem) }
        WideButton("Set it", .main) {
            // The page may have been open a while: look at the clock again.
            if let late = OrderGuard.problem(t, price: typed, untilMs: untilMs, nowMs: AppModel.nowMs(), bid: quote?.bid, ask: quote?.ask) { note = late; return }
            act("Set. The order is cancelled by itself if that happens before it fills.") { try await $0.setOrderGuard(try OrderGuard.body(t, price: typed, untilMs: untilMs)) }
        }
        .disabled(busy || problem != nil)
    }

    private func name(_ o: CoreOrder) -> String {
        "\(Format.directionTag(o.kind)) \(Format.volume(o.volume)) \(marketName(model.markets.label(o.symbol))) at \(Format.price(o.price, digits: digits(o)))"
    }
    private func digits(_ o: CoreOrder) -> Int { model.state?.specs[o.symbol]?.digits ?? 2 }
    private func words(_ g: OrderGuard, _ o: CoreOrder) -> String {
        var parts: [String] = []
        if let p = g.price { parts.append("if the price reaches \(Format.price(p, digits: digits(o)))") }
        if let ms = g.untilMs { parts.append("at \(Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened))") }
        return "Cancelled " + parts.joined(separator: ", or ")
    }
    private func read() async {
        if !orders.contains(where: { $0.ticket == ticket }) { ticket = 0 }
        guard let client = model.client else { return }
        do { let list = try await client.orderGuards(); if model.client === client { guards = list } } catch { if !Task.isCancelled { note = model.describe(error) } }
    }
    private func act(_ done: String, _ work: @escaping (DeskClient) async throws -> Void) {
        guard !busy, let client = model.client else { return }
        busy = true; note = nil
        Task {
            do { try await work(client); note = done; price = ""; timed = false; ticket = 0; await read() } catch { note = model.describe(error) }
            busy = false
        }
    }
}
