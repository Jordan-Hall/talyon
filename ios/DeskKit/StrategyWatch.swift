import Foundation

/// How near each strategy is to a trade, and an alert's set-up waiting to be placed.
public struct WatchedStrategy: Identifiable, Equatable {
    public var id, name, symbol, mode, state, line: String
    public var nearness: Double
    public var alert: String?

    public init(_ d: JSONDoc) {
        id = Doc.str(d["id"]) + "|" + Doc.str(d["symbol"])
        name = Doc.str(d["name"]); symbol = Doc.str(d["symbol"]); mode = Doc.str(d["mode"]); state = Doc.str(d["state"]); line = Doc.str(d["line"])
        nearness = min(1, max(0, Doc.num(d["nearness"])))
        alert = RawJSON.text(d["alert_id"]).flatMap { $0.isEmpty ? nil : $0 }
    }

    public static func list(_ data: Data) throws -> [WatchedStrategy] {
        guard let rows = try JSONSerialization.jsonObject(with: data) as? [Any] else { throw ConnectionProblem("The engine\u{2019}s answer could not be read.") }
        return rows.map { WatchedStrategy(RawJSON.dict($0)) }
    }

    public var stateWords: String {
        switch state {
        case "setup": return "Set-up now"
        case "near": return "Near"
        case "waiting": return "Waiting"
        default: return "Off"
        }
    }
}

/// Lets a strategy take the broker's smallest lot on a small account.
public struct LowAccountOverrides {
    public struct Row: Identifiable, Equatable {
        public var id, name, currency: String
        public var strategyOn, on, eligible: Bool
        public var threshold: Double

        /// "500.00 GBP", an amount in a sentence.
        public var below: String { "\(Format.number(threshold)) \(currency)" }
        public func status(account: String) -> String {
            if !on { return "Off. Normal sizing applies." }
            if !strategyOn { return "Saved. This strategy is paused now." }
            if currency != account { return "Saved. This account\u{2019}s currency does not match." }
            return eligible ? "Active. The smallest lot may risk more than your percentage limit." : "Stays on. Normal sizing applies at this equity."
        }
        public var warning: String {
            "For \(name), the broker\u{2019}s smallest lot below \(below) may risk more than its target and more than the account\u{2019}s percentage limit. A stop it has is kept, and the whole account can be lost. This does not arm the account or turn on a paused strategy."
        }
    }
    public var account: JSONDoc
    public var rows: [Row]

    public init(_ d: JSONDoc) {
        account = Doc.obj(d["account"])
        rows = Doc.docs(d["strategies"]).map {
            Row(id: Doc.str($0["id"]), name: Doc.str($0["name"]), currency: Doc.str($0["currency"]), strategyOn: Doc.isTrue($0["strategy_enabled"]),
                on: Doc.isTrue($0["enabled"]), eligible: Doc.isTrue($0["eligible"]), threshold: Doc.num($0["threshold_cash"]))
        }
    }
    public func isFor(_ a: MobileAccount) -> Bool {
        RawJSON.number(account["login"]) == Double(a.login) && Doc.str(account["server"]) == a.server && Doc.str(account["currency"]) == a.currency
    }
    public static func body(_ account: MobileAccount, _ row: Row, on: Bool) throws -> Data {
        try RawJSON.data(["account": ["login": account.login, "server": account.server, "currency": account.currency] as JSONDoc,
                          "strategy_id": row.id, "enabled": on, "expected_enabled": row.on, "acknowledge": on] as [String: Any])
    }
}

extension DeskClient {
    public func strategyWatch() async throws -> [WatchedStrategy] { try WatchedStrategy.list(try await call(request("/strategies/watch"))) }
    public func placeStrategyAlert(_ id: String) async throws -> BrokerResult { try Self.decode(BrokerResult.self, try await call(request("/strategies/alerts/\(Self.part(id))/place", method: "POST"))) }
    /// False when it was already gone.
    public func dismissStrategyAlert(_ id: String) async throws -> Bool { Doc.isTrue(try RawJSON.object(try await call(request("/strategies/alerts/\(Self.part(id))/dismiss", method: "POST")))["ok"]) }
    public func lowAccountOverrides() async throws -> LowAccountOverrides { LowAccountOverrides(try RawJSON.object(try await call(request("/execution/low-account-override")))) }
    public func setLowAccountOverride(_ body: Data) async throws -> LowAccountOverrides { LowAccountOverrides(try RawJSON.object(try await call(request("/execution/low-account-override", method: "PUT", body: body)))) }
}
