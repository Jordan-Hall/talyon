import DeskKit
import SwiftUI

/// The confirming sheet behind every card action (docs/DESIGN.md, Actions and
/// confirmation). It sends the Android app's request to
/// POST /execution/trade-action: the change, and the trade and account as
/// the owner reviewed them, so the engine refuses it if either moved.
///
/// An answer that never arrived may still have reached the broker, so that
/// request is kept and only ever sent again byte for byte: the engine answers
/// a repeated mutation id with its first answer, never a second trade.
struct TradeActionSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss

    let action: TradeAction
    let account: MobileAccount
    let reviewedScope: BrokerReceiptScope
    @State private var reviewed: ManagedTrade
    @State private var entryText: String
    @State private var stopText: String
    @State private var targetText: String
    /// Pending orders only: a filled position always keeps a stop and a target.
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
        account = item.account
        reviewedScope = item.receiptScope
        _reviewed = State(initialValue: t)
        _entryText = State(initialValue: TradeMath.format(t.entry))
        _stopText = State(initialValue: t.sl > 0 ? TradeMath.format(t.sl) : "")
        _targetText = State(initialValue: t.tp > 0 ? TradeMath.format(t.tp) : "")
        _removeStop = State(initialValue: t.pending && t.sl <= 0)
        _removeTarget = State(initialValue: t.pending && t.tp <= 0)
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
        let digits = spec?.digits ?? 2
        let live = state?.findTrade(ticket: reviewed.ticket, pending: reviewed.pending)
        let changed = live?.version != reviewed.version || state.map { MobileAccount($0) } != account
        let proposal = proposed(spec: spec, quote: quote)
        let unknown = sentBody != nil && !accepted
        let armed = state?.engine.armed == true
        let destructive = (action == .close || action == .cancel) && !accepted && !unknown
        let canConfirm = !sending && (accepted || unknown || (proposal.operation != nil && !changed && armed && model.connected))

        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    HStack(spacing: Theme.Space.s) {
                        DirectionTag(wire: reviewed.direction)
                        Text("\(marketName(model.markets.label(reviewed.symbol))) · #\(reviewed.ticket)").textRole(.titleM)
                    }
                    Text("\(Format.volume(reviewed.volume)) lots · \(account.currency) account \(account.login)")
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    Divider()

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

                    if let problem = proposal.problem, sentBody == nil, !accepted {
                        Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution)
                    }
                    if changed && sentBody == nil && !accepted {
                        Text("This trade changed at the broker or is no longer open. Review the new values before going on.")
                            .textRole(.bodyM).foregroundStyle(Theme.caution)
                        if let live {
                            Button("Review the new values") { reload(live) }
                                .textRole(.labelL)
                                .frame(minHeight: Theme.minTap)
                        }
                    }
                    if !armed && !accepted {
                        Text("Arm the engine on the Engine page to change trades.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    }
                    if let message {
                        Text(message).textRole(.bodyM).foregroundStyle(accepted ? Theme.text : Theme.caution)
                    }
                    if unknown {
                        Text("Checking again sends the same request: if the engine already did it, it reports that and does nothing new.")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    if sending { ProgressView().frame(maxWidth: .infinity) }

                    Button {
                        if accepted { dismiss() } else { submit(proposal.operation) }
                    } label: {
                        Text(confirmLabel(unknown: unknown)).textRole(.labelL)
                            .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(destructive ? Theme.down : Theme.accent)
                    .foregroundStyle(destructive ? Color.white : Theme.onAccent)
                    .disabled(!canConfirm)

                    Button {
                        dismiss()
                    } label: {
                        Text(unknown ? "Close this and check MT5" : (accepted ? "Close" : "Keep it as it is"))
                            .textRole(.labelL)
                            .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.bordered)
                    .disabled(sending)
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled(sending)
    }

    // MARK: - fields

    @ViewBuilder private func editFields(spec: CoreSpec?, digits: Int) -> some View {
        if reviewed.pending {
            PriceField(label: "Entry", text: $entryText, enabled: editable)
        } else {
            LevelRow(label: "Entry (filled, cannot change)", value: Format.price(reviewed.entry, digits: digits))
        }
        PriceField(label: "Stop", text: $stopText, enabled: editable && !removeStop)
        if reviewed.pending {
            Toggle("Remove the stop", isOn: $removeStop).disabled(!editable).frame(minHeight: Theme.minTap)
        }
        PriceField(label: "Target", text: $targetText, enabled: editable && !removeTarget)
        if reviewed.pending {
            Toggle("Remove the target", isOn: $removeTarget).disabled(!editable).frame(minHeight: Theme.minTap)
            if removeStop && reviewed.sl > 0 {
                Text("You are removing the stop: nothing at the broker will limit a loss once it fills.")
                    .textRole(.titleS).foregroundStyle(Theme.caution)
            }
        } else {
            Text("A position keeps both a stop and a target at the broker. To take either away, close the position.")
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        if let stop = try? TradeMath.parse(stopText), !removeStop {
            let entry = reviewed.pending ? ((try? TradeMath.parse(entryText)) ?? reviewed.entry) : reviewed.entry
            if let cash = TradeLevels.cashAt(buy: reviewed.buy, entry: entry, level: stop, volume: reviewed.volume, spec: spec) {
                LevelRow(label: "If the stop is hit", value: Format.money(cash, currency: account.currency))
                Text("Before fees and slippage. A stop at the broker is not a guaranteed price.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
        LevelRow(label: "Stop", value: "\(Format.price(reviewed.sl, digits: digits)) → \(removeStop ? "none" : stopText)")
        LevelRow(label: "Target", value: "\(Format.price(reviewed.tp, digits: digits)) → \(removeTarget ? "none" : targetText)")
    }

    @ViewBuilder private func breakevenFields(spec: CoreSpec?, quote: CoreTick?, digits: Int) -> some View {
        let be = spec.map {
            TradeMath.breakeven(buy: reviewed.buy, entry: reviewed.entry, currentStop: reviewed.sl,
                                bid: quote?.bid ?? 0, ask: quote?.ask ?? 0, limits: $0.tradeLimits)
        }
        LevelRow(label: "Stop now", value: Format.price(reviewed.sl, digits: digits))
        LevelRow(label: "Stop at entry", value: be.map { Format.price($0.price, digits: digits) } ?? "not available yet")
        LevelRow(label: "Target (unchanged)", value: Format.price(reviewed.tp, digits: digits))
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
        Text("Percentages round down to the broker's lot step. This closes at market, so the result can differ. What is left keeps its stop and target.")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
    }

    // MARK: - the change

    private var editable: Bool { !sending && sentBody == nil && !accepted }

    private var title: String {
        switch action {
        case .edit: return reviewed.pending ? "Edit pending order" : (reviewed.sl > 0 ? "Move stop" : "Set stop")
        case .breakeven: return "Breakeven"
        case .partial: return "Partial"
        case .close: return "Close position"
        case .cancel: return "Cancel pending order"
        }
    }

    /// Says what happens, with the verb of the action ("Close 0.04 lots at market").
    private func confirmLabel(unknown: Bool) -> String {
        if sending {
            switch action {
            case .edit: return reviewed.pending ? "Saving…" : "Moving the stop…"
            case .breakeven: return "Moving the stop…"
            case .partial: return "Closing part…"
            case .close: return "Closing…"
            case .cancel: return "Cancelling…"
            }
        }
        if accepted { return "Done" }
        if unknown { return "Check the same request again" }
        switch action {
        case .edit: return reviewed.pending ? "Save the order" : (reviewed.sl > 0 ? "Move the stop" : "Set the stop")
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
        case .edit: return reviewed.pending ? "Order changed. The broker took it." : "Stop moved. The broker took it."
        case .breakeven: return "Stop at breakeven. Fees, financing and slippage are not covered."
        case .partial: return "Part closed. The rest keeps its stop and target."
        case .close: return "Closed. The broker took the close."
        case .cancel: return "Cancelled. The broker took it."
        }
    }

    /// The operation the fields describe, or why there is none.
    private func proposed(spec: CoreSpec?, quote: CoreTick?) -> (operation: TradeOperation?, problem: String?) {
        switch action {
        case .close:
            return reviewed.pending ? (nil, "Use Cancel for a pending order.") : (.close, nil)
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
                guard reviewed.editablePending else { throw TradeProblem("Edit this order in MT5, so its stop-limit or expiry is kept.") }
                if reviewed.pending {
                    let sl = try removeStop ? 0 : TradeMath.price(stopText, tick: limits.tick)
                    let tp = try removeTarget ? 0 : TradeMath.price(targetText, tick: limits.tick)
                    let entry = try TradeMath.price(entryText, tick: limits.tick)
                    return (.edit(sl: sl, tp: tp, entry: entry), nil)
                }
                guard !stopText.trimmingCharacters(in: .whitespaces).isEmpty else { throw TradeProblem("Enter a stop.") }
                guard !targetText.trimmingCharacters(in: .whitespaces).isEmpty else {
                    throw TradeProblem("Enter a target too: a position keeps both a stop and a target at the broker.")
                }
                let sl = try TradeMath.price(stopText, tick: limits.tick)
                let tp = try TradeMath.price(targetText, tick: limits.tick)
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
                message = "The request could not be written: \(error.localizedDescription)"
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
                    message = "The broker refused the change: \(result.error.isEmpty ? "no reason given" : result.error). Refresh before trying again."
                }
            } catch let e as DeskError {
                if !checkingAgain && !TradeWords.outcomeUnknown(e), let saved = receipt {
                    do { try receiptStore.settle(saved.reviewId); receipt = nil; sentBody = nil }
                    catch { message = "The saved request could not be settled. Check the original request on Trades."; sending = false; return }
                }
                let unknownNow = sentBody != nil
                message = TradeWords.problem(e) + (unknownNow
                    ? " The outcome is not confirmed. Check with the same request; do not make the change again as a new one."
                    : "")
            } catch {
                message = "The answer did not arrive, so the outcome is not confirmed. Check with the same request. Nothing was repeated."
            }
            sending = false
        }
    }

    /// Start again from the broker's current values for this trade.
    private func reload(_ live: ManagedTrade) {
        reviewed = live
        entryText = TradeMath.format(live.entry)
        stopText = live.sl > 0 ? TradeMath.format(live.sl) : ""
        targetText = live.tp > 0 ? TradeMath.format(live.tp) : ""
        removeStop = live.pending && live.sl <= 0
        removeTarget = live.pending && live.tp <= 0
        message = nil
    }
}

private enum TradeReviewProblem: LocalizedError {
    case changed, pending
    var errorDescription: String? {
        switch self {
        case .changed: return "The original account or member changed. Refresh Trades before reviewing again."
        case .pending: return "A saved broker request is unconfirmed. Check the original request on Trades before making another change."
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
                .keyboardType(.decimalPad)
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
