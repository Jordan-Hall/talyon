import Foundation

/// Arming and connection wording, shared with the Android app's EngineScreen.
public enum EngineText {
    /// "Waiting on the broker: 1 order, 2 stop moves" — how many unconfirmed
    /// commands and of what kind; the ids are for a log. Nil when none.
    public static func uncertainSummary(_ ids: [String]) -> String? {
        guard !ids.isEmpty else { return nil }
        var counts: [(String, Int)] = []
        for id in ids {
            let kind: String
            if id.contains("-trail-") { kind = "stop move" }
            else if id.contains("-close-") { kind = "close" }
            else if id.contains("-cancel-") { kind = "cancel" }
            else { kind = "order" }
            if let i = counts.firstIndex(where: { $0.0 == kind }) { counts[i].1 += 1 } else { counts.append((kind, 1)) }
        }
        return "Waiting on the broker: " + counts.map { "\($0.1) \($0.0)\($0.1 == 1 ? "" : "s")" }.joined(separator: ", ")
    }

    /// What the Armed panel says under the word: what acts on its own, or
    /// that the stops at the broker still hold.
    public static func armHint(_ engine: EngineStatus?) -> String {
        if engine?.armed == true {
            return "Trades on its own while armed: signal trades, breakeven, trailing stops and layering."
        }
        if let other = engine?.lease, !(engine?.leaseMine ?? false) {
            return "This account is armed on another device (\(other.engineId)). Disarm it there first: only one can trade an account at a time."
        }
        return "Nothing trades on its own. Stops and targets already at the broker still hold."
    }

    public static let armWarning = "While armed, the app places and changes orders on its own: signal trades, breakeven, trailing stops and layering. " +
        "Only one device can be armed on an account at a time. " +
        "Confirm that the account and server are yours before continuing."

    /// "up · 120 ms" or "down".
    public static func brokerLink(_ engine: EngineStatus) -> String {
        engine.transportUp ? "up · \(engine.staleMs ?? 0) ms" : "down"
    }

    /// "demo" or "real money", in words: a broker that does not say demo,
    /// contest or sim is treated as real money.
    public static func accountKind(_ state: CoreState) -> String {
        state.looksReal ? "real money" : "demo"
    }
}
