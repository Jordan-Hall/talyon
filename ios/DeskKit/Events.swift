import Foundation

/// One event from the engine's `/events` stream: its type ("snapshot",
/// "tick", "mutation", "lease", "signal_queued", …) and its JSON.
public struct DeskEvent: Equatable {
    public var type: String
    public var data: Data

    public init(type: String, data: Data) {
        self.type = type
        self.data = data
    }
}

/// Reads the `/events` server-sent-event stream a line at a time, the way
/// the Android CoreClient.parseSseLine does. `event:` names the next data
/// line; `data:` carries the JSON; `:` lines are keep-alives. The engine's
/// events are internally tagged, so a data line without a name still says
/// its type, and blank lines (which a line reader may drop) are not needed.
public struct SSEParser {
    private var name = ""

    public init() {}

    public mutating func feed(_ line: String) -> DeskEvent? {
        if line.isEmpty {
            name = ""
            return nil
        }
        if line.hasPrefix(":") { return nil }
        if line.hasPrefix("event:") {
            name = line.dropFirst("event:".count).trimmingCharacters(in: .whitespaces)
            return nil
        }
        guard line.hasPrefix("data:") else { return nil }
        let payload = line.dropFirst("data:".count).trimmingCharacters(in: .whitespaces)
        let named = name
        name = ""
        guard !payload.isEmpty,
              let object = (try? JSONSerialization.jsonObject(with: Data(payload.utf8))) as? [String: Any] else { return nil }
        let type = named.isEmpty ? (object["type"] as? String ?? "") : named
        return DeskEvent(type: type, data: Data(payload.utf8))
    }
}

extension CoreState {
    /// A `snapshot` event over the last `/state`. Snapshots carry the account
    /// but not the engine block or the daily target, so those are kept from
    /// before; without that a snapshot would read as disarmed with the broker
    /// link down. Quotes are merged, newest winning.
    public func applying(snapshot: CoreState) -> CoreState {
        var next = snapshot
        next.engine = engine
        next.dailyTarget = dailyTarget
        if next.serverUtcOffsetSeconds == nil { next.serverUtcOffsetSeconds = serverUtcOffsetSeconds }
        if next.accountMode == nil { next.accountMode = accountMode }
        next.quotes = mergedQuotes(quotes, with: Array(snapshot.quotes.values))
        return next
    }
}

/// `quotes` with each tick applied, unless the one held is newer.
public func mergedQuotes(_ quotes: [String: CoreTick], with ticks: [CoreTick]) -> [String: CoreTick] {
    var out = quotes
    for t in ticks where !t.symbol.isEmpty {
        if let held = out[t.symbol], held.timeMs > t.timeMs { continue }
        out[t.symbol] = t
    }
    return out
}
