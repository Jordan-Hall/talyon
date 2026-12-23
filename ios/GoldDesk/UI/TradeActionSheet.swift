import DeskKit
import SwiftUI

/// The confirming sheet behind every card action (docs/DESIGN.md, Actions and
/// confirmation). On MT5 it sends
/// POST /execution/trade-action: the change, and the trade and account as
/// the trader reviewed them, so the engine refuses it if either moved.
///
/// An answer that never arrived may still have reached the broker, so that
/// request is kept and only ever sent again byte for byte: the engine answers
/// a repeated mutation id with its first answer, never a second trade.
struct TradeActionSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss

    let action: TradeAction
    let key: AccountKey
    let account: MobileAccount
    let reviewedScope: BrokerReceiptScope
    @State private var reviewed: ManagedTrade
    @State private var entryText: String
    @State private var stopText: String
    @State private var targetText: String
    /// For a waiting order or a paper trade. The engine never takes a stop or
    /// target away from an open MT5 trade that has one.
    @State private var removeStop: Bool
    @State private var removeTarget: Bool
    @State private var lotsText: String
    /// The exact request sent, kept while its outcome is unknown.
    @State private var sentBody: Data?
    @State private var receipt: PendingTradeAction?
    private let receiptStore = PendingTradeActionStore.applicationStore(origin: .native)
    @State private var accepted = false
    @State private var sending = false
    @State private var message: String?

    init(item: TradeSheetItem, spec: CoreSpec?) {
        let t = item.trade
        action = item.action
        key = item.key
        account = item.account
        reviewedScope = item.receiptScope
        _reviewed = State(initialValue: t)
        _entryText = State(initialValue: TradeMath.format(t.entry))
        _stopText = State(initialValue: t.sl > 0 ? TradeMath.format(t.sl) : "")
        _targetText = State(initialValue: t.tp > 0 ? TradeMath.format(t.tp) : "")
        _removeStop = State(initialValue: false)
        _removeTarget = State(initialValue: false)
        var lots = ""
        if let limits = spec?.tradeLimits {
            if let half = TradeMath.fraction(t.volume, 50, limits) {
                lots = TradeMath.format(half.close)
            } else if let least = try? TradeMath.split(t.volume, limits.minimum, limits) {
                lots = TradeMath.format(least.close)
            }
        }
        _lotsText = State(initialValue: lots)
    }

    var body: some View {
        let state = model.state
        let spec = state?.specs[reviewed.symbol]
        let quote = model.quotes[reviewed.symbol]
        let live = state?.findTrade(ticket: reviewed.ticket, pending: reviewed.pending)
        let proposal = proposed(spec: spec, quote: quote)
        let unknown = sentBody != nil && !accepted
        let sameAccount = model.account == key && state.map { MobileAccount($0) } == account
        // It closed, filled or was cancelled while this was open, before anything was sent.
        let gone = editable && state != nil && live == nil && sameAccount
        let changed = live?.version != reviewed.version || !sameAccount
        let canConfirm = !sending && (accepted || unknown || (proposal.operation != nil && !changed && model.tradingLocked == nil))

        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    heading
                    Divider()
                    // Once it is sent, prices and warnings about the trade stop: only the answer counts.
                    if editable {
                        if gone {
                            Text(reviewed.pending ? "This order is no longer waiting." : "This trade is no longer open.")
                                .textRole(.bodyL)
                        } else {
                            fields(spec: spec, quote: quote)
                            warnings(problem: proposal.problem, changed: changed, live: live)
                        }
                    }
                    answer(unknown: unknown)
                    if !gone {
                        confirmButton(proposal.operation, unknown: unknown, enabled: canConfirm)
                    }
                    if !accepted { leaveButton(unknown: unknown, gone: gone) }
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle(title)
            .smallTitle()
        }
        .interactiveDismissDisabled(sending)
    }

    /// The trade as it was when the sheet opened.
    @ViewBuilder private var heading: some View {
        HStack(spacing: Theme.Space.s) {
            DirectionTag(wire: reviewed.direction)
            Text("\(marketName(model.markets.label(reviewed.symbol))) · #\(reviewed.ticket)").textRole(.titleM)
        }
        Text("\(Format.volume(reviewed.volume)) lots · \(key.isPaper ? "paper account" : "\(account.currency) account \(account.login)")")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
    }

    @ViewBuilder private func fields(spec: CoreSpec?, quote: CoreTick?) -> some View {
        let digits = spec?.digits ?? 2
        switch action {
        case .edit: editFields(spec: spec, digits: digits)
        case .breakeven: breakevenFields(spec: spec, quote: quote, digits: digits)
        case .partial: partialFields(spec: spec)
        case .close:
            Text("Close all \(Format.volume(reviewed.volume)) lots of this position at market. This cannot be undone. Other positions and pending orders are not changed.")
                .textRole(.bodyL)
        case .cancel:
            Text("Cancel this unfilled order only. If it fills before the request arrives, it stays open as a position.")
                .textRole(.bodyL)
        }
    }

    @ViewBuilder private func warnings(problem: String?, changed: Bool, live: ManagedTrade?) -> some View {
        if let problem { Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution) }
        if changed {
            Text("This trade or its account has changed. Look at the new values before you go on.")
                .textRole(.bodyM).foregroundStyle(Theme.caution)
            if let live {
                Button("Show the new values") { reload(live) }
                    .textRole(.labelL)
                    .frame(minHeight: Theme.minTap)
            }
        }
        if let locked = model.tradingLocked { Text(locked).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
    }

    @ViewBuilder private func answer(unknown: Bool) -> some View {
        if let message { Text(message).textRole(accepted ? .bodyL : .bodyM).foregroundStyle(accepted ? Theme.text : Theme.caution) }
        if unknown, !sending {
            Text("Asking again sends the same request, so nothing is done twice.")
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        if sending { ProgressView().frame(maxWidth: .infinity) }
    }

    private func confirmButton(_ operation: TradeOperation?, unknown: Bool, enabled: Bool) -> some View {
        let destructive = (action == .close || action == .cancel) && !accepted && !unknown
        return Button {
            if accepted { dismiss() } else { submit(operation) }
        } label: {
            Text(confirmLabel(unknown: unknown)).textRole(.labelL)
                .frame(maxWidth: .infinity, minHeight: Theme.minTap)
        }
        .buttonStyle(.borderedProminent)
        .tint(destructive ? Theme.down : Theme.accent)
        .foregroundStyle(destructive ? Theme.background : Theme.onAccent)
        .disabled(!enabled)
    }

    private func leaveButton(unknown: Bool, gone: Bool) -> some View {
        Button {
            dismiss()
        } label: {
            Text(unknown ? "Close this and check MT5" : gone ? "Close" : "Keep it as it is")
                .textRole(.labelL)
                .frame(maxWidth: .infinity, minHeight: Theme.minTap)
        }
        .buttonStyle(.bordered)
        .disabled(sending)
    }

    // MARK: - fields

    @ViewBuilder private func editFields(spec: CoreSpec?, digits: Int) -> some View {
        if reviewed.pending {
            PriceField(label: "Entry", text: $entryText, enabled: editable)
        } else {
            LevelRow(label: "Entry (filled, cannot change)", value: Format.price(reviewed.entry, digits: digits))
        }
        PriceField(label: "Stop", text: $stopText, enabled: editable && !removeStop)
        if canRemove && reviewed.sl > 0 {
            Toggle("Remove the stop", isOn: $removeStop).disabled(!editable).frame(minHeight: Theme.minTap)
        }
        PriceField(label: "Target", text: $targetText, enabled: editable && !removeTarget)
        if canRemove && reviewed.tp > 0 {
            Toggle("Remove the target", isOn: $removeTarget).disabled(!editable).frame(minHeight: Theme.minTap)
        }
        Text(canRemove ? "Leave either one empty if you do not want it."
             : reviewed.sl > 0 || reviewed.tp > 0
                ? "You can move the stop or target this open trade has, but not take it away. Leave one it does not have empty if you do not want it."
                : "Leave either one empty if you do not want it. Once an open trade has a stop or target, you can move it but not take it away.")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        if let stop = try? TradeMath.parse(stopText), !removeStop {
            let entry = reviewed.pending ? ((try? TradeMath.parse(entryText)) ?? reviewed.entry) : reviewed.entry
            if let cash = TradeLevels.cashAt(buy: reviewed.buy, entry: entry, level: stop, volume: reviewed.volume, spec: spec) {
                LevelRow(label: "If the stop is hit", value: Format.money(cash, currency: account.currency))
                Text("Before fees and slippage. A stop at the broker is not a guaranteed price.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
        LevelRow(label: "Stop", value: change(reviewed.sl, removeStop ? "" : stopText, digits))
        LevelRow(label: "Target", value: change(reviewed.tp, removeTarget ? "" : targetText, digits))
    }

    /// Whether the stop or target it has can be taken away.
    private var canRemove: Bool { reviewed.pending || key.isPaper }

    /// "2,350.0 to 2,352.0", with "none" for one that is not there.
    private func change(_ old: Double, _ new: String, _ digits: Int) -> String {
        "\(old > 0 ? Format.price(old, digits: digits) : "none") → \(new.trimmingCharacters(in: .whitespaces).isEmpty ? "none" : new)"
    }

    /// A stop or target as typed; empty means none.
    private func level(_ text: String, removed: Bool, had: Double, name: String, tick: Double) throws -> Double {
        if removed { return 0 }
        if text.trimmingCharacters(in: .whitespaces).isEmpty {
            if had <= 0 { return 0 }
            throw TradeProblem(canRemove ? "Enter the \(name), or choose Remove the \(name)."
                                         : "This open trade has a \(name), so it keeps one. Move it, or close the trade.")
        }
        return try TradeMath.price(text, tick: tick)
    }

    @ViewBuilder private func breakevenFields(spec: CoreSpec?, quote: CoreTick?, digits: Int) -> some View {
        let be = spec.map {
            TradeMath.breakeven(buy: reviewed.buy, entry: reviewed.entry, currentStop: reviewed.sl,
                                bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, limits: $0.tradeLimits)
        }
        LevelRow(label: "Stop now", value: reviewed.sl > 0 ? Format.price(reviewed.sl, digits: digits) : "none")
        LevelRow(label: "Stop at entry", value: be.map { Format.price($0.price, digits: digits) } ?? "not available yet")
        LevelRow(label: "Target (unchanged)", value: reviewed.tp > 0 ? Format.price(reviewed.tp, digits: digits) : "none")
        Text(be?.explanation ?? "Waiting for the broker's details for this market.").textRole(.bodyM)
    }

    @ViewBuilder private func partialFields(spec: CoreSpec?) -> some View {
        let limits = spec?.tradeLimits
        HStack(spacing: Theme.Space.s) {
            ForEach([25, 50, 75], id: \.self) { percent in
                let split = limits.flatMap { TradeMath.fraction(reviewed.volume, percent, $0) }
                Button {
                    if let split { lotsText = TradeMath.format(split.close) }
                } label: {
                    Text("\(percent)%").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.bordered)
                .disabled(!editable || split == nil)
            }
        }
        PriceField(label: "Lots to close", text: $lotsText, enabled: editable)
        if let limits, let lots = try? TradeMath.parse(lotsText), let split = try? TradeMath.split(reviewed.volume, lots, limits) {
            LevelRow(label: "Share closed", value: "\(Format.number(split.actualPercent, digits: 1))% · \(Format.volume(split.close)) lots")
            LevelRow(label: "Left open", value: "\(Format.volume(split.remaining)) lots")
            LevelRow(label: "About", value: Format.money(reviewed.net * split.close / reviewed.volume, currency: account.currency))
        }
        Text("Percentages round down to the broker's lot step. This closes at market, so the result can differ. What is left keeps any stop and target it has.")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
    }

    // MARK: - the change

    private var editable: Bool { !sending && sentBody == nil && !accepted }

    private var title: String {
        switch action {
        case .edit: return reviewed.pending ? "Change the order" : "Stop and target"
        case .breakeven: return "Breakeven"
        case .partial: return "Partial"
        case .close: return "Close position"
        case .cancel: return "Cancel the order"
        }
    }

    /// Says what happens, with the verb of the action ("Close 0.04 lots at market").
    private func confirmLabel(unknown: Bool) -> String {
        if sending {
            switch action {
            case .edit: return "Saving…"
            case .breakeven: return "Moving the stop…"
            case .partial: return "Closing part…"
            case .close: return "Closing…"
            case .cancel: return "Cancelling…"
            }
        }
        if accepted { return "Done" }
        if unknown { return "Ask what happened" }
        switch action {
        case .edit: return reviewed.pending ? "Save the order" : "Save the stop and target"
        case .breakeven: return "Move the stop to breakeven"
        case .partial:
            let lots = (try? TradeMath.parse(lotsText)).map(Format.volume) ?? "part"
            return "Close \(lots) lots at market"
        case .close: return "Close \(Format.volume(reviewed.volume)) lots at market"
        case .cancel: return "Cancel this order"
        }
    }

    private var doneMessage: String {
        switch action {
        case .edit: return reviewed.pending ? "Order changed." : "Stop and target saved."
        case .breakeven: return "Stop at breakeven. Fees, financing and slippage are not covered."
        case .partial: return "Part closed. The rest keeps any stop and target it has."
        case .close: return "Closed."
        case .cancel: return "Cancelled."
        }
    }

    /// The operation the fields describe, or why there is none.
    private func proposed(spec: CoreSpec?, quote: CoreTick?) -> (operation: TradeOperation?, problem: String?) {
        switch action {
        case .close:
            return reviewed.pending ? (nil, "Use Cancel for a waiting order.") : (.close, nil)
        case .cancel:
            return reviewed.pending ? (.cancel, nil) : (nil, "Use Close for a position.")
        default:
            break
        }
        guard let spec, TradeMath.valid(spec.tradeLimits) else {
            return (nil, "The broker's details for this market have not loaded yet.")
        }
        let limits = spec.tradeLimits
        do {
            switch action {
            case .edit:
                guard reviewed.editablePending else { throw TradeProblem("Change this order in MT5, so its stop-limit or expiry is kept.") }
                let sl = try level(stopText, removed: removeStop, had: reviewed.sl, name: "stop", tick: limits.tick)
                let tp = try level(targetText, removed: removeTarget, had: reviewed.tp, name: "target", tick: limits.tick)
                if reviewed.pending {
                    let entry = try TradeMath.price(entryText, tick: limits.tick)
                    return (.edit(sl: sl, tp: tp, entry: entry), nil)
                }
                guard sl != reviewed.sl || tp != reviewed.tp else { return (nil, nil) }
                return (.edit(sl: sl, tp: tp, entry: nil), nil)
            case .breakeven:
                let be = TradeMath.breakeven(buy: reviewed.buy, entry: reviewed.entry, currentStop: reviewed.sl,
                                             bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, limits: limits)
                guard be.available else { throw TradeProblem(be.explanation + ".") }
                return (.breakeven(price: be.price), nil)
            case .partial:
                let split = try TradeMath.split(reviewed.volume, TradeMath.parse(lotsText), limits)
                return (.partial(volume: split.close), nil)
            case .close, .cancel:
                return (nil, nil)
            }
        } catch {
            return (nil, (error as? TradeProblem)?.message ?? error.localizedDescription)
        }
    }

    private func submit(_ operation: TradeOperation?) {
        if key.isPaper { changePaper(operation); return }
        guard !sending, !accepted, let client = model.client else { return }
        let checkingAgain = sentBody != nil
        let body: Data
        if let kept = sentBody {
            body = kept
        } else {
            guard let operation else { return }
            do {
                guard let state = model.state, MobileAccount(state) == account else { throw TradeReviewProblem.changed }
                let scope = BrokerReceiptScope.capture(brand: model.brand.id, accountMode: state.accountMode, source: hub.historySource)
                guard scope == reviewedScope else { throw TradeReviewProblem.changed }
                guard try receiptStore.pending(login: String(account.login), server: account.server, scope: scope).isEmpty,
                      try PendingTradeActionStore.applicationStore().pending(login: String(account.login), server: account.server, scope: scope).isEmpty,
                      try PendingEntryOrderStore.applicationStore().pending(login: account.login, server: account.server, scope: scope).isEmpty else { throw TradeReviewProblem.pending }
                let id = UUID().uuidString.lowercased()
                body = try TradeActionRequest(account: account, trade: reviewed, operation: operation, mutationId: "mobile:\(id)").json()
                let saved = PendingTradeAction(reviewId: id, login: String(account.login), server: account.server, request: body, scope: scope, origin: .native)
                try receiptStore.remember(saved)
                receipt = saved
            } catch {
                message = "\(error.localizedDescription) Nothing was sent."
                return
            }
        }
        sentBody = body
        sending = true
        message = nil
        Task {
            do {
                guard let saved = receipt else { throw TradeReviewProblem.changed }
                let state = try await client.state()
                guard model.client === client, state.login == account.login, state.server == account.server,
                      BrokerReceiptScope.capture(brand: model.brand.id, accountMode: state.accountMode, source: hub.historySource) == saved.scope else { throw TradeReviewProblem.changed }
                let result = try await client.tradeAction(body)
                try receiptStore.settle(saved.reviewId)
                receipt = nil
                if result.ok {
                    accepted = true
                    message = doneMessage
                    await model.refresh()
                } else {
                    // A definite refusal: the next attempt is a new request.
                    sentBody = nil
                    message = "The broker refused the change: \(result.error.isEmpty ? "no reason given" : result.error)"
                }
            } catch let e as DeskError {
                if !checkingAgain && !TradeWords.outcomeUnknown(e), let saved = receipt {
                    do { try receiptStore.settle(saved.reviewId); receipt = nil; sentBody = nil }
                    catch { message = "What was sent could not be cleared. Check it on Trades."; sending = false; return }
                }
                let unknownNow = sentBody != nil
                message = TradeWords.problem(e) + (unknownNow
                    ? " It may or may not have gone through. Ask what happened before you change anything else."
                    : "")
            } catch {
                message = "The answer did not arrive, so this may or may not have gone through. Ask what happened."
            }
            sending = false
        }
    }

    /// A paper account answers at once and keeps no request to ask about.
    private func changePaper(_ operation: TradeOperation?) {
        guard !sending, !accepted, let operation else { return }
        sending = true
        message = nil
        Task {
            let result = await model.changeTrade(reviewed, operation, on: key)
            accepted = result.isDone
            message = accepted ? doneMessage : result.words
            sending = false
        }
    }

    /// Start again from the broker's current values for this trade.
    private func reload(_ live: ManagedTrade) {
        reviewed = live
        entryText = TradeMath.format(live.entry)
        stopText = live.sl > 0 ? TradeMath.format(live.sl) : ""
        targetText = live.tp > 0 ? TradeMath.format(live.tp) : ""
        removeStop = false
        removeTarget = false
        message = nil
    }
}

private enum TradeReviewProblem: LocalizedError {
    case changed, pending
    var errorDescription: String? {
        switch self {
        case .changed: return "The account changed. Go back to Trades and look again."
        case .pending: return "An earlier order or change has no answer yet. Check it on Trades first."
        }
    }
}

/// A price or lot field that takes a point or a comma.
struct PriceField: View {
    var label: String
    @Binding var text: String
    var enabled: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(label).textRole(.labelM).foregroundStyle(Theme.textMuted)
            TextField(label, text: $text)
                .keys(.decimal)
                .textRole(.titleM)
                .padding(.horizontal, Theme.Space.m)
                .frame(minHeight: Theme.minTap)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.surface))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
                .disabled(!enabled)
                .opacity(enabled ? 1 : 0.5)
        }
    }
}

/// A label and a value on one line, in the sheet.
struct LevelRow: View {
    var label: String
    var value: String

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(label).textRole(.bodyM).foregroundStyle(Theme.textMuted)
            Spacer()
            Text(value).textRole(.titleM).multilineTextAlignment(.trailing)
        }
        .accessibilityElement(children: .combine)
    }
}
