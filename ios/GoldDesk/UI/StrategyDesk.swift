import DeskKit
import SwiftUI

/// What the Strategies page holds: the saved strategies, how each is doing,
/// and the ready-made ones. Every change is made on the settings as they are
/// on the engine at that moment, so another device's change is never lost.
@MainActor
final class StrategyDesk: ObservableObject {
    @Published private(set) var settings: JSONDoc?
    @Published private(set) var stats: [JSONDoc] = []
    @Published private(set) var library: StrategyLibrary?
    @Published private(set) var packs: [MarketPack]?
    @Published private(set) var busy = false
    @Published var problem: String?
    @Published var note: String?
    private weak var client: DeskClient?

    var rows: [LabRow] { StrategyLab.rows(settings.map(StrategyLab.list) ?? [], stats: stats) }
    var watched: [String] { RawJSON.list(settings?["symbols"]).compactMap { $0 as? String } }
    func row(_ id: String) -> LabRow? { rows.first { $0.id == id } }
    func name(_ id: String) -> String { row(id)?.name ?? id }

    func load(_ model: AppModel) async {
        guard let client = model.client else { settings = nil; stats = []; return }
        if self.client !== client { settings = nil; stats = []; library = nil; packs = nil; problem = nil; note = nil }
        self.client = client
        do {
            let fresh = try await client.settings()
            guard self.client === client else { return }
            settings = fresh
            problem = nil
            if let now = try? await client.strategyStats(), self.client === client { stats = now }
        } catch { if !Task.isCancelled, self.client === client { problem = model.describe(error) } }
    }

    func loadReady(_ model: AppModel) async {
        guard let client = model.client else { return }
        do {
            if library == nil { let all = try await client.strategyLibrary(); guard self.client === client else { return }; library = all }
            if packs == nil { let all = try await client.strategyPacks(); guard self.client === client else { return }; packs = all }
        } catch { if !Task.isCancelled { problem = model.describe(error) } }
    }

    /// True once the engine has saved it.
    @discardableResult
    func write(_ model: AppModel, done: String, _ change: (JSONDoc) throws -> JSONDoc) async -> Bool {
        guard !busy, let client = model.client else { return false }
        busy = true; problem = nil; note = nil
        defer { busy = false }
        do {
            let next = try change(try await client.settings())
            guard model.client === client else { throw TradeProblem("The account changed. Nothing was saved.") }
            settings = try await client.saveSettings(next)
            note = done
            Device.say(done)
            if let now = try? await client.strategyStats(), self.client === client { stats = now }
            return true
        } catch { problem = model.describe(error); return false }
    }

    func setMode(_ model: AppModel, _ row: LabRow, _ mode: RunMode) async {
        let words: String
        switch mode {
        case .auto: words = "\(row.name) is on Auto: it places trades itself."
        case .alert: words = "\(row.name) is on Alert: it tells you, you place it."
        case .off: words = "\(row.name) is off."
        }
        await write(model, done: words) { try StrategyLab.switching(row.id, to: mode, in: $0) }
    }
    @discardableResult
    func save(_ model: AppModel, _ strategies: [JSONDoc], done: String) async -> Bool {
        await write(model, done: done) { live in strategies.reduce(live) { StrategyLab.saving($1, in: $0) } }
    }
}
