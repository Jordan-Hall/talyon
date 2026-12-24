import Foundation

/// The engine's strategy routes. Nothing here saves a strategy: that is always
/// a change to the live settings.
extension DeskClient {
    static func part(_ text: String) -> String {
        text.addingPercentEncoding(withAllowedCharacters: CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")) ?? ""
    }
    private func ask(_ path: String, _ body: JSONDoc? = nil, seconds: TimeInterval = 60) async throws -> JSONDoc {
        var r = request(path, method: body == nil ? "GET" : "POST", body: try body.map { try RawJSON.data($0) })
        r.timeoutInterval = seconds
        return try RawJSON.object(try await call(r))
    }
    private func askList(_ path: String, _ body: JSONDoc? = nil) async throws -> [Any] {
        let data = try await call(request(path, method: body == nil ? "GET" : "POST", body: try body.map { try RawJSON.data($0) }))
        guard let list = try JSONSerialization.jsonObject(with: data) as? [Any] else { throw ConnectionProblem("The answer could not be read.") }
        return list
    }

    public func strategyStats() async throws -> [JSONDoc] { try await askList("/strategies/stats").compactMap { $0 as? JSONDoc } }
    public func strategyLibrary() async throws -> StrategyLibrary { StrategyLibrary(try await ask("/strategies/library")) }
    public func strategyPacks() async throws -> [MarketPack] { MarketPack.parse(try await ask("/strategies/packs")) }
    public func findStrategies(_ body: JSONDoc) async throws -> StrategyFinder { StrategyFinder.parse(try await ask("/ai/strategy/discover", body, seconds: 300)) }
    public func readStrategy(_ text: String) async throws -> StrategyReading { StrategyReading.parse(try await ask("/strategies/read", ["text": text]), pine: false) }
    public func importPineStrategy(_ source: String) async throws -> StrategyReading {
        StrategyReading.parse(try await ask("/strategies/import-pine", ["source": source]), pine: true)
    }
    /// Why the engine would refuse this strategy, or nil when it would take it.
    public func strategyProblem(_ strategy: JSONDoc) async throws -> String? {
        let answer = try await ask("/strategies/check", strategy)
        return RawJSON.bool(answer["ok"]) == true ? nil : RawJSON.text(answer["problem"]) ?? "The engine would not take this strategy."
    }
    /// Replays a strategy as edited, without saving it.
    public func testStrategy(_ strategy: JSONDoc, money: JSONDoc) async throws -> JSONDoc {
        let body: JSONDoc = ["strategy": strategy, "symbol": StrategyBuilder.symbols(strategy).first ?? "", "bars": 1500]
        return try await ask("/strategies/test", body.merging(money) { _, new in new }, seconds: 300)
    }
    public func backtest(_ id: String, money: JSONDoc) async throws -> JSONDoc { try await ask("/strategies/\(Self.part(id))/backtest?bars=1500", money, seconds: 300) }
    public func groupBacktest(_ id: String, symbol: String, money: JSONDoc) async throws -> JSONDoc {
        try await ask("/strategies/\(Self.part(id))/group_backtest?symbol=\(Self.part(symbol))&bars=1500", money, seconds: 300)
    }
    public func walkForward(_ id: String) async throws -> JSONDoc { try await ask("/strategies/\(Self.part(id))/walkforward", [:], seconds: 600) }
    /// Makes one switched-off copy for each session. The answer's notes say what was made.
    public func splitStrategy(_ id: String) async throws -> (copies: [JSONDoc], notes: [String]) {
        let answer = try await ask("/strategies/\(Self.part(id))/split", [:])
        return (RawJSON.list(answer["copies"]).compactMap { $0 as? JSONDoc }, RawJSON.list(answer["notes"]).compactMap { $0 as? String })
    }
    public func bestSettings(_ strategy: JSONDoc) async throws -> JSONDoc {
        try await ask("/strategies/optimise", ["strategy": strategy, "symbol": StrategyBuilder.symbols(strategy).first ?? "", "bars": 2000], seconds: 600)
    }
    public func sweepChoices(_ strategy: JSONDoc) async throws -> [Sweep.Choice] {
        Sweep.choices(try await askList("/strategies/sweep/choices", ["strategy": strategy, "symbol": StrategyBuilder.symbols(strategy).first ?? ""]))
    }
    public func sweep(_ body: JSONDoc) async throws -> JSONDoc { try await ask("/strategies/sweep", body, seconds: 900) }
    public func replayPortfolio(_ research: JSONDoc) async throws -> JSONDoc { try await ask("/research/portfolio", research, seconds: 600) }
}
