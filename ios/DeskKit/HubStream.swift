import Foundation

/// One frame of the hub's `/v1/stream` WebSocket (docs/HUB.md, Live stream).
public enum HubFrame: Equatable {
    case hello(latestId: Int64, heartbeatSecs: Int)
    case signal(HubSignal)
    /// Every 25 s. Its `last_id` is what this socket has sent, which starts at
    /// 0 on a quiet socket: it is never a resume point.
    case ping(lastId: Int64)
    /// The access token expired; the hub closes the socket next.
    case reauth
    case other(String)

    public static func parse(_ text: String) -> HubFrame? {
        guard let data = text.data(using: .utf8),
              let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let type = obj["type"] as? String else { return nil }
        func int(_ key: String) -> Int64 { (obj[key] as? NSNumber)?.int64Value ?? 0 }
        switch type {
        case "hello": return .hello(latestId: int("latest_id"), heartbeatSecs: Int(int("heartbeat_secs")).nonZero ?? 25)
        case "ping": return .ping(lastId: int("last_id"))
        case "reauth": return .reauth
        case "signal":
            guard let s = try? JSONDecoder().decode(HubSignal.self, from: data) else { return nil }
            return .signal(s)
        default: return .other(type)
        }
    }
}

private extension Int {
    var nonZero: Int? { self == 0 ? nil : self }
}

/// Where the stream resumes after a reconnect: the highest signal id this
/// phone has handled.
///
/// A phone that has never connected asks for no backlog and starts from the
/// hub's latest id, so a fresh install is not handed every signal ever sent
/// as a burst of notifications.
public struct HubResumePoint: Equatable {
    public private(set) var lastId: Int64?

    public init(lastId: Int64? = nil) { self.lastId = lastId }

    /// The `since` to send, or nil on a first connect.
    public var since: Int64? { lastId }

    public mutating func hello(latestId: Int64) {
        if lastId == nil { lastId = latestId }
    }

    /// True for a signal not seen before; its id becomes the resume point.
    public mutating func accept(_ id: Int64) -> Bool {
        if let last = lastId, id <= last { return false }
        lastId = id
        return true
    }

    /// Pings carry the socket's own count, not the phone's: never a reason to move.
    public mutating func ping(_ lastId: Int64) {}
}

/// How long to wait before reconnect attempt `attempt` (0 first): 1, 2, 4 …
/// seconds, never more than a minute. The count starts again after a hello.
public func hubBackoff(attempt: Int) -> TimeInterval {
    min(60, pow(2, Double(max(0, min(attempt, 10)))))
}

/// The hub's signals as the Signals page lists them: newest first, one card
/// per channel message (an edit replaces the card it corrects), each id once.
public struct HubSignalFeed: Equatable {
    public private(set) var items: [HubSignal] = []
    public var limit: Int

    public init(limit: Int = 100) { self.limit = limit }

    /// True when the feed changed.
    @discardableResult
    public mutating func add(_ signal: HubSignal) -> Bool {
        if items.contains(where: { $0.id == signal.id }) { return false }
        items.removeAll { $0.messageKey == signal.messageKey }
        items.append(signal)
        items.sort { $0.id > $1.id }
        if items.count > limit { items.removeLast(items.count - limit) }
        return true
    }
}
