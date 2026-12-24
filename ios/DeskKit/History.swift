import Foundation

/// One closed (or partly closed) position aggregated from its deals, as the
/// Android History screen builds it.
public struct ClosedTrade: Equatable, Identifiable {
    public var positionId: Int64
    public var symbol: String
    public var side: String
    public var openTime: Int64
    public var closeTime: Int64
    public var entry: Double
    public var exit: Double
    public var volume: Double
    public var profit: Double
    public var swap: Double
    public var commission: Double
    /// "tp", "sl" or "" (manual or other), from the broker's stamp on the exit deal.
    public var closeReason: String
    /// The opening comment: "AUTO m15_breakout_v1", a channel name, "mobile".
    public var openComment: String
    /// The price of the stop or target that closed it, when the broker stamped it.
    public var closeLevel: Double?

    public var id: Int64 { positionId }
    public var isBuy: Bool { side == "buy" }
    public var net: Double { profit + swap + commission }

    /// Where the trade came from, against the channels the desk knows now.
    public func source(channels: [ChannelRef]) -> TradeSource {
        TradeOrigin.sourceOf(openComment, channels: channels)
    }

    /// The channel it came from, when its comment names one the desk knows.
    public func channel(_ channels: [ChannelRef]) -> ChannelRef? {
        TradeOrigin.channelOf(openComment, channels: channels)
    }

    /// "✓ Target", "✕ Stop" or "Closed".
    public var closeWords: String {
        closeReason == "tp" ? Tokens.Glyph.traded + " Target" : closeReason == "sl" ? Tokens.Glyph.failed + " Stop" : "Closed"
    }

    /// How it closed, as a mark and a word: "✓ target", "✕ stop" or "closed".
    public var closeLabel: String {
        switch closeReason {
        case "tp": return Tokens.Glyph.traded + " target"
        case "sl": return Tokens.Glyph.failed + " stop"
        default: return "closed"
        }
    }
}

/// Group deals by position: entries give the open, exits the close and P&L.
/// Newest close first. A position with no exit yet is still open and left out.
public func aggregateTrades(_ deals: [CoreDeal]) -> [ClosedTrade] {
    let groups = Dictionary(grouping: deals, by: \.positionId)
    var trades: [ClosedTrade] = []
    for (_, rows) in groups {
        let ins = rows.filter { $0.entry == "in" || $0.entry == "in_out" }
        let outs = rows.filter { $0.entry == "out" || $0.entry == "in_out" }
        guard !ins.isEmpty, !outs.isEmpty else { continue }
        let volOut = outs.reduce(0) { $0 + $1.volume }
        let volIn = ins.reduce(0) { $0 + $1.volume }
        guard volOut > 0, volIn > 0 else { continue }
        let comments = outs.map { $0.comment.lowercased() }
        let reason: String
        if comments.contains(where: { $0.contains("[tp") || $0.contains("take profit") }) { reason = "tp" }
        else if comments.contains(where: { $0.contains("[sl") || $0.contains("stop loss") }) { reason = "sl" }
        else { reason = "" }
        trades.append(ClosedTrade(
            positionId: rows[0].positionId,
            symbol: ins[0].symbol,
            side: ins[0].side,
            openTime: ins.map(\.time).min() ?? 0,
            closeTime: outs.map(\.time).max() ?? 0,
            entry: ins.reduce(0) { $0 + $1.price * $1.volume } / volIn,
            exit: outs.reduce(0) { $0 + $1.price * $1.volume } / volOut,
            volume: volOut,
            profit: rows.reduce(0) { $0 + $1.profit },
            swap: rows.reduce(0) { $0 + $1.swap },
            commission: rows.reduce(0) { $0 + $1.commission },
            closeReason: reason,
            openComment: ins.first(where: { !$0.comment.trimmingCharacters(in: .whitespaces).isEmpty })?.comment ?? "",
            closeLevel: outs.lazy.compactMap { TradeReview.stamped($0.comment)?.price }.first
        ))
    }
    return trades.sorted { ($0.closeTime, $0.positionId) > ($1.closeTime, $1.positionId) }
}

/// Midnight of the broker's server day containing `now`, in unix seconds.
public func serverDayStart(_ now: Int64, offsetSeconds: Int64) -> Int64 {
    let shifted = now + offsetSeconds
    let day = shifted >= 0 ? shifted / 86_400 : (shifted - 86_399) / 86_400
    return day * 86_400 - offsetSeconds
}
