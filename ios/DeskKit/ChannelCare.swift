import Foundation

/// How a channel is really being used, and the engine's advice about it.
public struct ChannelStanding: Identifiable, Equatable {
    public var id: Int64
    public var name, setMode, realMode, reason: String
    public var held, suggested, approved, dismissed: Bool
    /// False when the engine holds weak channels back without asking.
    public var asks: Bool

    public init(_ d: JSONDoc, asks: Bool = true) {
        self.asks = asks
        id = Int64(Doc.num(d["id"])); name = Doc.str(d["name"]); setMode = Doc.str(d["configured_mode"]); realMode = Doc.str(d["effective_mode"]); reason = Doc.str(d["reason"])
        held = Doc.isTrue(d["held"]); suggested = Doc.isTrue(d["hold_suggested"]); approved = Doc.isTrue(d["hold_approved"]); dismissed = Doc.isTrue(d["hold_dismissed"])
    }

    /// Only what needs saying: nil for a channel that is used as it is set.
    public var words: String? {
        if held { return ("Held back: it is set to \(ChannelStanding.label(setMode)) but works as \(ChannelStanding.label(realMode)). \(reason)".trimmed
            + (asks ? "" : " Weak channels are held back without asking, so this cannot be changed for one channel.")) }
        guard setMode == "auto" else { return nil }
        if suggested && !dismissed { return "Results are weak. \(reason)".trimmed }
        if suggested { return "You chose to keep it on Auto. \(reason)".trimmed }
        return nil
    }
    public var canHold: Bool { suggested && !approved && setMode == "auto" }
    public var canKeep: Bool { asks && setMode == "auto" && (held || suggested) && !dismissed }
    static func label(_ mode: String) -> String { mode == "auto" ? "Auto" : mode == "notify" ? "Ask me" : "Off" }

    public static func list(_ data: Data) throws -> [ChannelStanding] {
        let d = try RawJSON.object(data), asks = !Doc.isFalse(d["ask_first"])
        return Doc.docs(d["channels"]).map { ChannelStanding($0, asks: asks) }
    }
}

/// "Stop copying at a loss", for one channel.
public struct CopyStop: Equatable {
    public var on = false
    public var amount = 0.0
    /// Else an amount of money.
    public var percent = false
    public var closeTrades = false
    public init() {}

    public init(_ d: JSONDoc) {
        on = Doc.isTrue(d["enabled"]); amount = Doc.num(d["amount"]); percent = Doc.str(d["unit"]) == "pct_balance"; closeTrades = Doc.isTrue(d["close_trades"])
    }
    public var problem: String? {
        guard on else { return nil }
        if !amount.isFinite || amount <= 0 { return "Set a loss above 0." }
        return percent && amount > 100 ? "Use 100% or less." : nil
    }
    public func body() throws -> Data { try RawJSON.data(["enabled": on, "amount": amount, "unit": percent ? "pct_balance" : "money", "close_trades": closeTrades] as [String: Any]) }
    public func summary(_ currency: String) -> String {
        guard on else { return "Off: this channel is copied whatever it loses." }
        let limit = percent ? "\(Format.volume(amount))% of the balance" : "\(Format.number(amount)) \(currency)"
        return "Stops copying after a loss of \(limit). Its open trades \(closeTrades ? "are closed" : "stay as they are")."
    }
}

public struct CopyStopStatus: Identifiable, Equatable {
    public var id: Int64
    public var name, currency, reason: String
    public var stop: CopyStop
    public var sinceMs, pausedMs: Int64?
    public var limit, total: Double
    public var pausedLoss: Double?

    public init(_ d: JSONDoc) {
        id = Int64(Doc.num(d["channel_id"])); name = Doc.str(d["name"]); currency = Doc.str(d["currency"]); reason = Doc.str(d["reason"])
        stop = CopyStop(Doc.obj(d["copy_stop"]))
        sinceMs = RawJSON.number(d["since_ms"]).map { Int64($0) }; pausedMs = RawJSON.number(d["paused_at_ms"]).map { Int64($0) }
        limit = Doc.num(d["limit"]); total = Doc.num(d["total"]); pausedLoss = RawJSON.number(d["paused_loss"])
    }
    public var paused: Bool { pausedMs != nil }

    /// "Copying stopped: this channel lost 120.00 GBP since 14 Nov."
    public func pausedWords(_ zone: TimeZone = .current) -> String? {
        guard paused else { return nil }
        guard let since = sinceMs ?? pausedMs else { return reason }
        return "Copying stopped: this channel lost \(Format.number(abs(pausedLoss ?? total))) \(currency) since \(CopyStopStatus.day(since, zone))."
    }
    public func progress(_ zone: TimeZone = .current) -> String? {
        guard let sinceMs, stop.on, !paused else { return nil }
        return "Since \(CopyStopStatus.day(sinceMs, zone)): \(Format.money(total, currency: currency)), of a \(Format.number(limit)) \(currency) limit."
    }
    static func day(_ ms: Int64, _ zone: TimeZone) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_GB"); f.timeZone = zone; f.dateFormat = "d MMM"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
    public static func list(_ data: Data) throws -> [CopyStopStatus] { Doc.docs(try RawJSON.object(data)["channels"]).map(CopyStopStatus.init) }
}

extension DeskClient {
    public func standings() async throws -> [ChannelStanding] { try ChannelStanding.list(try await call(request("/standings"))) }
    public func holdChannel(_ id: Int64, _ hold: Bool) async throws -> [ChannelStanding] {
        try ChannelStanding.list(try await call(request("/standings/hold", method: "POST", body: try RawJSON.data(["channel_id": id, "hold": hold] as [String: Any]))))
    }
    public func copyStops() async throws -> [CopyStopStatus] { try CopyStopStatus.list(try await call(request("/signals/copy-stop"))) }
    public func setCopyStop(_ id: Int64, _ stop: CopyStop) async throws -> [CopyStopStatus] {
        try CopyStopStatus.list(try await call(request("/signals/copy-stop/\(id)", method: "PUT", body: try stop.body())))
    }
    public func copyAgain(_ id: Int64) async throws -> [CopyStopStatus] { try CopyStopStatus.list(try await call(request("/signals/copy-stop/\(id)/reset", method: "POST"))) }
}
