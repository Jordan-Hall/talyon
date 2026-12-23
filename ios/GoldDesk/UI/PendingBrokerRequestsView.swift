import DeskKit
import SwiftUI

struct PendingBrokerRequestsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @Environment(\.scenePhase) private var phase
    @State private var actions: [PendingTradeAction] = []
    @State private var entries: [PendingEntryOrder] = []
    @State private var busy = false
    @State private var message: String?
    private let nativeStore = PendingTradeActionStore.applicationStore(origin: .native)
    private let rnStore = PendingTradeActionStore.applicationStore()
    private let entryStore = PendingEntryOrderStore.applicationStore()

    private struct Identity: Hashable { let login: Int64; let server: String; let scope: BrokerReceiptScope }
    private var identity: Identity? {
        guard let state = model.engineState, model.engineConnected else { return nil }
        return Identity(login: state.login, server: state.server,
                        scope: BrokerReceiptScope.capture(brand: model.brand.id, accountMode: state.accountMode, source: hub.historySource))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            if !actions.isEmpty || !entries.isEmpty {
                Text("Waiting for an answer").textRole(.titleS)
                Text("These were sent, but the answer never came. Check each one before you make another change.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                ForEach(actions, id: \.reviewId) { action in
                    if let metadata = try? action.metadata() {
                        VStack(alignment: .leading, spacing: Theme.Space.xs) {
                            Text("\(metadata["symbol"] ?? "") · #\(metadata["ticket"] ?? "")").textRole(.labelL)
                            Text(details(action.request)).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                            checkButton { check(action: action) }
                        }.padding(Theme.Space.s).background(Theme.surface).clipShape(RoundedRectangle(cornerRadius: Theme.Radius.panel))
                    }
                }
                ForEach(entries, id: \.id) { entry in
                    if let metadata = try? entry.metadata() {
                        VStack(alignment: .leading, spacing: Theme.Space.xs) {
                            Text("\(marketName(model.markets.label(metadata["symbol"] as? String ?? ""))), \(metadata["side"] as? String ?? "")").textRole(.labelL)
                            Text("New order, \(Format.volume(metadata["volume"] as? Double ?? 0)) lots").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                            checkButton { check(entry: entry) }
                        }.padding(Theme.Space.s).background(Theme.surface).clipShape(RoundedRectangle(cornerRadius: Theme.Radius.panel))
                    }
                }
            }
            if let message { Text(message).textRole(.bodyM).accessibilityLabel(message) }
            if message != nil { Button("Look again") { reload() }.disabled(busy) }
        }
        .task(id: identity) { reload() }
        .onReceive(NotificationCenter.default.publisher(for: .brokerReceiptsChanged)) { _ in reload() }
        .onChange(of: phase) { _, value in
            if value == .active { reload() } else { actions = []; entries = [] }
        }
    }

    private func checkButton(_ action: @escaping () -> Void) -> some View {
        Button("Ask what happened", action: action).buttonStyle(.borderedProminent).foregroundStyle(Theme.onAccent).disabled(busy || phase != .active)
            .frame(minHeight: Theme.minTap)
    }
    private func details(_ data: Data) -> String {
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let operation = object["operation"] as? [String: Any] else { return "A change to a trade" }
        let fields = ["entry", "sl", "tp", "volume", "price"].compactMap { key in
            (operation[key] as? NSNumber).map { "\(["sl": "stop", "tp": "target", "volume": "lots"][key] ?? key) \($0.stringValue)" }
        }
        return ([operation["action"] as? String ?? "Change"] + fields).joined(separator: ", ")
    }
    private func reload() {
        guard phase == .active, let identity else { actions = []; entries = []; return }
        do {
            actions = try nativeStore.pending(login: String(identity.login), server: identity.server, scope: identity.scope)
                + rnStore.pending(login: String(identity.login), server: identity.server, scope: identity.scope)
            entries = try entryStore.pending(login: identity.login, server: identity.server, scope: identity.scope)
        } catch { actions = []; entries = []; message = "What was sent before could not be read. Look at the account in MT5 before you make a change." }
    }
    private func check(action: PendingTradeAction) {
        let store = action.origin == .native ? nativeStore : rnStore
        check(login: action.login, server: action.server, scope: action.scope,
              send: { client in try await client.tradeAction(action.request) }, settle: { try store.settle(action.reviewId) })
    }
    private func check(entry: PendingEntryOrder) {
        check(login: String(entry.login), server: entry.server, scope: entry.scope,
              send: { client in try await client.sendOrder(entry.request) }, settle: { try entryStore.settle(entry.id) })
    }
    private func check(login: String, server: String, scope: BrokerReceiptScope,
                       send: @escaping (DeskClient) async throws -> BrokerResult, settle: @escaping () throws -> Void) {
        guard !busy, phase == .active, let client = model.client else { return }
        busy = true; message = nil
        Task { @MainActor in
            defer { busy = false }
            do {
                let state = try await client.state()
                guard model.client === client, String(state.login) == login, state.server == server,
                      phase == .active,
                      BrokerReceiptScope.capture(brand: model.brand.id, accountMode: state.accountMode, source: hub.historySource) == scope else { throw RecoveryProblem.changed }
                let result = try await send(client)
                try settle()
                message = result.ok ? "It went through." : "It was refused: \(result.error.isEmpty ? "no reason given" : result.error)"
                reload()
                await model.refresh()
            } catch {
                message = "Still no answer. Ask again when the account it was for is connected."
            }
        }
    }
    private enum RecoveryProblem: Error { case changed }
}
