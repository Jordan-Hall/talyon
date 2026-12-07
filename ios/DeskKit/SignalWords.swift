import Foundation

/// What the desk did with a channel's message, in the owner's words. A port
/// of the Android app's SignalWords (and its tests). The engine records its
/// reasons as code names ("NotASignal", `Refused("…")`,
/// "duplicate_of_open_basket"); this turns each into a sentence that says
/// what happened and, where there is one, what to do about it.
public enum SignalWords {
    /// The outcome as a mark and a word, so it never rests on colour.
    public static func outcome(_ outcome: String) -> String {
        switch outcome {
        case "placed": return "\(Tokens.Glyph.traded) Traded"
        case "managed": return "\(Tokens.Glyph.updated) Updated a trade"
        case "queued": return "? Waiting for you"
        case "failed": return "\(Tokens.Glyph.failed) Failed"
        case "withdrawn": return "\(Tokens.Glyph.cancelled) Cancelled"
        case "ignored": return "\(Tokens.Glyph.notTraded) Not traded"
        case "uncertain": return "! Not confirmed"
        case "": return "… Being read"
        default: return capitalisedFirst(outcome)
        }
    }

    /// Why a message went no further, as a sentence.
    public static func reason(_ raw: String) -> String {
        let r = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let refused = "Refused(\""
        if r.hasPrefix(refused), r.hasSuffix("\")"), r.count >= refused.count + 2 {
            var inner = String(r.dropFirst(refused.count).dropLast(2)).replacingOccurrences(of: "\\\"", with: "\"")
            while inner.hasSuffix(".") { inner.removeLast() }
            return "Refused: \(inner)."
        }
        switch r {
        case "ChannelOff": return "The channel is set to Off, so the desk only recorded it."
        case "UnknownChannel": return "The desk does not know this channel. Add it under Channels to trade it."
        case "NotASignal": return "No trade in this message: chat, results or commentary."
        case "AlreadySeen": return "This exact message was handled already."
        case "NothingToManage":
            return "An update for a trade the desk does not hold, usually one from before the channel was switched on."
        case "TooManyOpen": return "The channel already has as many trades open as it is allowed."
        case "NotFollowingManagement": return "The channel manages its own trades, and this one is set not to follow them."
        case "signal_already_decided": return "You had already answered this signal."
        case "duplicate_of_open_basket": return "The same call as a trade already open, so it was not placed twice."
        case "": return ""
        default: break
        }
        if r.hasPrefix("prior_delivery_uncertain") {
            return "An earlier attempt may have reached the broker, so it was not sent again. Check MT5 before acting."
        }
        if r.hasPrefix("processing interrupted") {
            return "The desk was interrupted while handling it. Check MT5 before acting."
        }
        return capitalisedFirst(r.replacingOccurrences(of: "_", with: " "))
    }

    /// A waiting signal as a sentence, "Sell Gold at market, 3 entries", and
    /// its stop, targets and risk in a second line that says plainly when the
    /// stop is the desk's own.
    public static func offer(_ p: CorePending) -> (head: String, detail: String) {
        let plan = p.plan
        let side = plan.side.lowercased() == "sell" ? "Sell" : "Buy"
        let at = plan.legs.first.map(\.entry).flatMap { $0 > 0 ? "at " + fmt($0) : nil } ?? "at market"
        let legs = plan.legs.count > 1 ? ", \(plan.legs.count) entries" : ""
        let head = "\(side) \(marketName(plan.symbol)) \(at)\(legs)"
        let stop = plan.stop > 0
            ? "Stop \(fmt(plan.stop))" + (plan.stopAssumed ? " (the channel gave none; this is the desk's)" : "")
            : "No stop"
        let targets = plan.targets.prefix(3).enumerated().map { "TP\($0.offset + 1) \(fmt($0.element))" }.joined(separator: ", ")
        var parts = [stop]
        if !targets.isEmpty { parts.append(targets) }
        if plan.riskCash > 0 { parts.append("risks \(fmt(plan.riskCash)) if stopped") }
        if plan.overBudget { parts.append("more than your risk limit") }
        return (head, parts.joined(separator: " · "))
    }

    /// Whether the offer's line should be read with care: over the risk
    /// limit, no stop, or a stop the desk assumed.
    public static func offerNeedsCare(_ p: CorePending) -> Bool {
        p.plan.overBudget || p.plan.stopAssumed || p.plan.stop <= 0
    }

    private static func fmt(_ v: Double) -> String { Format.number(v, digits: 2) }

    private static func capitalisedFirst(_ s: String) -> String { s.prefix(1).uppercased() + s.dropFirst() }
}
