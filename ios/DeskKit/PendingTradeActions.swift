import Foundation

public enum TradeReceiptOrigin: String, Codable, Equatable { case rn, native }

public struct PendingTradeAction: Codable, Equatable {
    public let reviewId: String
    public let login: String
    public let server: String
    public let request: Data
    public let scope: BrokerReceiptScope
    public let origin: TradeReceiptOrigin

    public init(reviewId: String, login: String, server: String, request: Data, scope: BrokerReceiptScope, origin: TradeReceiptOrigin = .rn) {
        self.reviewId = reviewId; self.login = login; self.server = server; self.request = request
        self.scope = scope
        self.origin = origin
    }

    private enum CodingKeys: String, CodingKey { case reviewId, login, server, request, scope, origin }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        reviewId = try values.decode(String.self, forKey: .reviewId)
        login = try values.decode(String.self, forKey: .login)
        server = try values.decode(String.self, forKey: .server)
        request = try values.decode(Data.self, forKey: .request)
        scope = try values.decode(BrokerReceiptScope.self, forKey: .scope)
        origin = try values.decodeIfPresent(TradeReceiptOrigin.self, forKey: .origin) ?? .rn
    }

    public func metadata() throws -> [String: String] {
        guard request.count <= 16384,
              let object = try JSONSerialization.jsonObject(with: request) as? [String: Any],
              Set(object.keys) == Set(["account", "ticket", "expected", "operation", "mutation_id"]),
              let account = object["account"] as? [String: Any],
              Set(account.keys) == Set(["login", "server", "currency"]),
              let expected = object["expected"] as? [String: Any],
              Set(expected.keys).isSubset(of: Set(["symbol", "direction", "volume", "entry", "sl", "tp", "stop_limit", "expiry"])),
              let operation = object["operation"] as? [String: Any],
              Set(operation.keys).isSubset(of: Set(["action", "sl", "tp", "entry", "volume", "price"])) else {
            throw PendingTradeActionProblem.invalid
        }
        struct Payload: Decodable {
            struct Expected: Decodable {
                let symbol: String; let direction: String?
                let volume: Double?; let entry: Double?; let sl: Double?; let tp: Double?
                let stop_limit: Double?; let expiry: Int64?
            }
            struct Operation: Decodable {
                let action: String; let entry: Double?; let sl: Double?; let tp: Double?; let volume: Double?; let price: Double?
            }
            let account: MobileAccount
            let ticket: Int64
            let expected: Expected
            let operation: Operation
            let mutation_id: String
        }
        let payload = try JSONDecoder().decode(Payload.self, from: request)
        guard UUID(uuidString: reviewId) != nil, payload.account.login > 0,
              String(payload.account.login) == login, payload.account.server == server,
              !server.isEmpty, payload.ticket > 0, !payload.expected.symbol.isEmpty,
              payload.mutation_id == "\(origin == .rn ? "rn-action:" : "mobile:")\(reviewId)",
              (origin == .rn ? ["close", "partial", "edit", "cancel"] : ["close", "partial", "edit", "cancel", "breakeven"]).contains(payload.operation.action) else {
            throw PendingTradeActionProblem.invalid
        }
        return ["id": reviewId, "ticket": String(payload.ticket), "symbol": payload.expected.symbol,
                "kind": payload.operation.action == "edit" ? (origin == .rn && payload.operation.entry != nil ? "edit" : "modify") : payload.operation.action]
    }
}

private enum PendingTradeActionProblem: Error { case invalid, replaced }

public final class PendingTradeActionStore {
    private let file: URL
    private let lock: NSLock
    private let origin: TradeReceiptOrigin

    public init(file: URL, origin: TradeReceiptOrigin = .rn) { self.file = file; self.origin = origin; self.lock = BrokerReceiptLocks.forFile(file) }

    public static func applicationStore(origin: TradeReceiptOrigin = .rn) -> PendingTradeActionStore {
        let directory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return PendingTradeActionStore(file: directory.appendingPathComponent(origin == .rn ? "rn-pending-trade-actions.json" : "native-pending-trade-actions.json"), origin: origin)
    }

    public func pending(login: String, server: String, scope: BrokerReceiptScope) throws -> [PendingTradeAction] {
        lock.lock(); defer { lock.unlock() }
        return try read().filter { $0.login == login && $0.server == server && $0.scope == scope }
    }

    public func remember(_ action: PendingTradeAction) throws {
        lock.lock(); defer { lock.unlock() }
        guard action.origin == origin else { throw PendingTradeActionProblem.invalid }
        _ = try action.metadata()
        var actions = try read()
        if let previous = actions.first(where: { $0.reviewId == action.reviewId }) {
            guard previous == action else { throw PendingTradeActionProblem.replaced }
            return
        }
        actions.append(action)
        try write(actions)
    }

    public func settle(_ reviewId: String) throws {
        lock.lock(); defer { lock.unlock() }
        try write(read().filter { $0.reviewId != reviewId })
    }

    private func read() throws -> [PendingTradeAction] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [] }
        let actions = try JSONDecoder().decode([PendingTradeAction].self, from: BrokerReceiptFiles.read(file))
        guard Set(actions.map(\.reviewId)).count == actions.count else { throw PendingTradeActionProblem.invalid }
        for action in actions { guard action.origin == origin else { throw PendingTradeActionProblem.invalid }; _ = try action.metadata() }
        return actions
    }

    private func write(_ actions: [PendingTradeAction]) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try BrokerReceiptFiles.write(JSONEncoder().encode(actions), to: file)
    }
}
