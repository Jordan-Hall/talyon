import Foundation

/// What the engine did when it was asked to change many trades at once
/// (`POST /orders/batch`, crates/talyon-orders).
public struct BatchResult: Equatable {
    public var changed: Int
    public var asked: Int
    /// Why some were not changed, in the broker's or the engine's words.
    public var problems: [String]

    public init(changed: Int, asked: Int, problems: [String] = []) {
        self.changed = changed; self.asked = asked; self.problems = problems
    }

    /// The engine needs the cushion: how far past the entry the stop goes.
    public static let moveWinners: [String: Any] = ["kind": "move_winners_to_be", "cushion_price": 0]

    public static func parse(_ data: Data) throws -> BatchResult {
        let root = try RawJSON.object(data)
        guard let rows = root["executed"] as? [Any] else { throw ConnectionProblem("The engine did not say what it changed. Check your trades.") }
        var out = BatchResult(changed: 0, asked: rows.count)
        for raw in rows {
            let row = RawJSON.dict(raw)
            if RawJSON.bool(row["ok"]) == true { out.changed += 1; continue }
            let ticket = RawJSON.number(row["ticket"]).map { "Trade \(Int64($0))" } ?? "One trade"
            let why = RawJSON.text(row["error"]).flatMap { $0.isEmpty ? nil : $0 } ?? "the broker refused it"
            out.problems.append("\(ticket): \(why).")
        }
        return out
    }

    /// "Moved the stop to entry on 2 of 3 trades. Trade 7: the broker refused it."
    public var stopWords: String {
        guard asked > 0 else { return "No stop was moved: no trade in profit has a stop short of its entry." }
        let first = changed == asked
            ? "Moved the stop to entry on \(changed) \(changed == 1 ? "trade" : "trades")."
            : "Moved the stop to entry on \(changed) of \(asked) trades."
        return ([first] + problems).joined(separator: " ")
    }
}

/// Words for "Move winners to breakeven", the same in every place that offers it.
public enum MoveWinnersWords {
    public static let title = "Move winners to breakeven"
    public static func ask(_ count: Int) -> String { "Move the stop to entry on trades in profit (\(count))?" }
    public static let about = "Every trade in profit gets its stop at its entry price, unless its stop is already there or better. Targets stay. Fees, financing and slippage are not covered."
}
