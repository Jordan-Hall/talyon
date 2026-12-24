import Foundation

public struct PendingEntryOrder: Codable, Equatable {
    public let id: String
    public let login: Int64
    public let server: String
    public let request: Data
    public let scope: BrokerReceiptScope

    public init(id: String, login: Int64, server: String, request: Data, scope: BrokerReceiptScope) {
        self.id = id; self.login = login; self.server = server; self.request = request
        self.scope = scope
    }

    /// What the saved order is. A stop is not needed: nothing but the trader's
    /// own rules asks for one, and the engine checks those. Orders saved by
    /// earlier versions, which always had one, are read the same way.
    public func metadata() throws -> [String: Any] {
        guard login > 0, !server.isEmpty, UUID(uuidString: id) != nil, request.count <= 16384,
              let body = try JSONSerialization.jsonObject(with: request) as? [String: Any],
              Set(body.keys).isSubset(of: Set(["client_mutation_id", "command", "risk_cash"])),
              body["client_mutation_id"] as? String == "rn:\(id)",
              let command = body["command"] as? [String: Any],
              let symbol = command["symbol"] as? String, !symbol.isEmpty,
              let volume = command["volume"] as? Double, volume.isFinite, volume > 0,
              let stop = command["sl"] as? Double, stop.isFinite, stop >= 0,
              let target = command["tp"] as? Double, target.isFinite, target >= 0,
              let comment = command["comment"] as? String, !comment.hasPrefix("st:") else { throw PendingEntryOrderProblem.invalid }
        if let risk = body["risk_cash"] {
            guard let cash = risk as? Double, cash.isFinite, cash >= 0 else { throw PendingEntryOrderProblem.invalid }
        }
        var metadata: [String: Any] = ["id": id, "symbol": symbol, "volume": volume]
        switch command["type"] as? String {
        case "market":
            guard Set(command.keys) == Set(["type", "symbol", "side", "volume", "sl", "tp", "comment"]),
                  let side = command["side"] as? String, ["buy", "sell"].contains(side) else { throw PendingEntryOrderProblem.invalid }
            metadata["side"] = side
        case "pending":
            guard Set(command.keys) == Set(["type", "symbol", "kind", "volume", "price", "stop_limit", "sl", "tp", "expiry", "comment"]),
                  let kind = command["kind"] as? String,
                  ["buy_limit", "sell_limit", "buy_stop", "sell_stop", "buy_stop_limit", "sell_stop_limit"].contains(kind),
                  let entry = command["price"] as? Double, entry.isFinite, entry > 0,
                  let limit = command["stop_limit"] as? Double, limit.isFinite, limit >= 0,
                  let expiry = command["expiry"] as? Double, expiry.isFinite, expiry >= 0,
                  expiry.rounded() == expiry, expiry <= 4102444800 else { throw PendingEntryOrderProblem.invalid }
            let buy = kind.hasPrefix("buy_")
            guard kind.hasSuffix("stop_limit") ? stop > 0 && limit > 0 && (buy ? limit <= entry : limit >= entry) : limit == 0 else { throw PendingEntryOrderProblem.invalid }
            metadata["side"] = buy ? "buy" : "sell"
            metadata["orderType"] = kind; metadata["entry"] = entry
            metadata["stopLimit"] = limit; metadata["expiry"] = expiry
        default: throw PendingEntryOrderProblem.invalid
        }
        return metadata
    }
}

private enum PendingEntryOrderProblem: Error { case invalid, replaced }

public final class PendingEntryOrderStore {
    private let file: URL
    private let lock: NSLock
    public init(file: URL) { self.file = file; self.lock = BrokerReceiptLocks.forFile(file) }
    public static func applicationStore() -> PendingEntryOrderStore {
        let directory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return PendingEntryOrderStore(file: directory.appendingPathComponent("rn-pending-entry-orders.json"))
    }
    public func pending(login: Int64, server: String, scope: BrokerReceiptScope) throws -> [PendingEntryOrder] {
        lock.lock(); defer { lock.unlock() }
        return try read().filter { $0.login == login && $0.server == server && $0.scope == scope }
    }
    public func remember(_ order: PendingEntryOrder) throws {
        lock.lock(); defer { lock.unlock() }
        _ = try order.metadata()
        var rows = try read()
        if let old = rows.first(where: { $0.id == order.id }) {
            guard old == order else { throw PendingEntryOrderProblem.replaced }
            return
        }
        rows.append(order)
        try write(rows)
    }
    public func settle(_ id: String) throws {
        lock.lock(); defer { lock.unlock() }
        try write(read().filter { $0.id != id })
    }
    private func read() throws -> [PendingEntryOrder] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [] }
        let rows = try JSONDecoder().decode([PendingEntryOrder].self, from: BrokerReceiptFiles.read(file))
        guard Set(rows.map(\.id)).count == rows.count else { throw PendingEntryOrderProblem.invalid }
        for row in rows { _ = try row.metadata() }
        return rows
    }
    private func write(_ rows: [PendingEntryOrder]) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try BrokerReceiptFiles.write(JSONEncoder().encode(rows), to: file)
    }
}
