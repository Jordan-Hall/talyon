import Foundation

// `/signals` and `/signals/history`, as the Android Signals screen reads them.

public struct CoreLeg: Decodable, Equatable {
    public var entry = 0.0
    public var volume = 0.0
    enum K: String, CodingKey { case entry, volume }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        entry = try c.value(.entry, 0)
        volume = try c.value(.volume, 0)
    }
}

public struct CorePlan: Decodable, Equatable {
    public var symbol = ""
    public var side = "buy"
    public var legs: [CoreLeg] = []
    public var stop = 0.0
    public var targets: [Double] = []
    public var stopAssumed = false
    public var riskCash = 0.0
    public var droppedLegs = 0
    public var overBudget = false

    public init() {}
    enum K: String, CodingKey { case symbol, side, legs, stop, targets, stop_assumed, risk_cash, dropped_legs, over_budget }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        symbol = try c.value(.symbol, "")
        side = try c.value(.side, "buy")
        legs = try c.value(.legs, [])
        stop = try c.value(.stop, 0)
        targets = try c.value(.targets, [])
        stopAssumed = try c.value(.stop_assumed, false)
        riskCash = try c.value(.risk_cash, 0)
        droppedLegs = try c.value(.dropped_legs, 0)
        overBudget = try c.value(.over_budget, false)
    }
}

/// A signal waiting for an answer: our reading of it, and the message itself.
/// SignalWords.offer says it as a sentence.
public struct CorePending: Decodable, Equatable, Identifiable {
    public var id = ""
    public var channelId: Int64 = 0
    public var channel = ""
    public var messageId: Int64 = 0
    public var atMs: Int64 = 0
    public var text = ""
    public var plan = CorePlan()

    enum K: String, CodingKey { case id, channel_id, channel, message_id, at_ms, text, plan }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.value(.id, "")
        channelId = try c.value(.channel_id, 0)
        channel = try c.value(.channel, "")
        messageId = try c.value(.message_id, 0)
        atMs = try c.value(.at_ms, 0)
        text = try c.value(.text, "")
        plan = try c.value(.plan, CorePlan())
    }
}

/// One signal's layers, carried as a single trade.
public struct SignalBasket: Decodable, Equatable, Identifiable {
    public var id = ""
    public var channelId: Int64 = 0
    public var channel = ""
    public var symbol = ""
    public var side = "buy"
    public var tickets: [Int64] = []
    public var stop = 0.0
    public var riskFree = false
    /// The targets the channel posted, TP1 first.
    public var targets: [Double] = []

    enum K: String, CodingKey { case id, channel_id, channel, symbol, side, tickets, stop, risk_free, targets }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.value(.id, "")
        channelId = try c.value(.channel_id, 0)
        channel = try c.value(.channel, "")
        symbol = try c.value(.symbol, "")
        side = try c.value(.side, "buy")
        tickets = try c.value(.tickets, [])
        stop = try c.value(.stop, 0)
        riskFree = try c.value(.risk_free, false)
        targets = try c.value(.targets, [])
    }
}

/// A channel's mode, as the engine stores it and as the owner reads it.
public enum ChannelMode: String, CaseIterable {
    case off
    case askMe = "notify"
    case auto

    /// Off / Ask me / Auto: the glossary's words, never "notify".
    public var label: String {
        switch self {
        case .off: return "Off"
        case .askMe: return "Ask me"
        case .auto: return "Auto"
        }
    }

    /// What the mode does, in one line.
    public var effect: String {
        switch self {
        case .off: return "Reads and records, trades nothing."
        case .askMe: return "Asks you before each trade."
        case .auto: return "Places each trade and tells you after."
        }
    }
}

/// One step of a channel's take-profit plan: at TP`target`, close
/// `closePct` of the original position, then move the stop as `stopAfter` says
/// ("keep", "breakeven" or "previous_target").
public struct TakeProfitStep: Decodable, Equatable {
    public var target = 1
    public var closePct = 0.0
    public var stopAfter = "keep"

    public init(target: Int, closePct: Double, stopAfter: String) {
        self.target = target
        self.closePct = closePct
        self.stopAfter = stopAfter
    }

    enum K: String, CodingKey { case target, close_pct, stop_after }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        target = try c.value(.target, 1)
        closePct = try c.value(.close_pct, 0)
        stopAfter = try c.value(.stop_after, "keep")
    }
}

/// The part of a channel's exit policy the app reads.
public struct ChannelExit: Decodable, Equatable {
    /// The posted target the broker holds as take-profit; 0 holds none.
    public var brokerTarget = 2
    /// One layer closes per target instead of a plan.
    public var staggerTargets = false

    public init(brokerTarget: Int = 2, staggerTargets: Bool = false) {
        self.brokerTarget = brokerTarget
        self.staggerTargets = staggerTargets
    }

    enum K: String, CodingKey { case broker_target, stagger_targets }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        brokerTarget = try c.value(.broker_target, 2)
        staggerTargets = try c.value(.stagger_targets, false)
    }
}

/// The parts of a channel's settings this app shows. Its mode is changed
/// through SettingsJSON, which rewrites that one key and nothing else.
public struct SignalChannel: Decodable, Equatable, Identifiable {
    public var id: Int64 = 0
    public var name = ""
    /// "off" | "notify" | "auto"; see `channelMode`.
    public var mode = "off"
    public var takeProfitPlan: [TakeProfitStep] = []
    public var exit = ChannelExit()

    public init(id: Int64, name: String, mode: String = "off", takeProfitPlan: [TakeProfitStep] = [], exit: ChannelExit = ChannelExit()) {
        self.id = id
        self.name = name
        self.mode = mode
        self.takeProfitPlan = takeProfitPlan
        self.exit = exit
    }

    enum K: String, CodingKey { case id, name, mode, take_profit_plan, exit }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.value(.id, 0)
        name = try c.value(.name, "")
        mode = try c.value(.mode, "off")
        takeProfitPlan = try c.value(.take_profit_plan, [])
        exit = try c.value(.exit, ChannelExit())
    }

    public var channelMode: ChannelMode { ChannelMode(rawValue: mode) ?? .off }

    /// "50% at TP1, 20% at TP2, rest runs to TP3; stop to breakeven after TP1".
    /// A port of the Android ChannelRules.summary.
    public var rulesSummary: String {
        if exit.staggerTargets { return "One target per layer: the deepest layer closes at TP1, the next at TP2" }
        if takeProfitPlan.isEmpty {
            return exit.brokerTarget == 0 ? "No plan: it all runs on the stop" : "No plan: all of it closes at TP\(exit.brokerTarget)"
        }
        let total = takeProfitPlan.reduce(0) { $0 + $1.closePct }
        let shares = takeProfitPlan.filter { $0.closePct > 0 }.map { "\(SignalChannel.percent($0.closePct))% at TP\($0.target)" }
        let last = takeProfitPlan.map(\.target).max() ?? 0
        var head = shares
        if total < 100 - 1e-9 {
            head.append(exit.brokerTarget == 0 ? "rest runs" : "rest runs to TP\(max(exit.brokerTarget, last + 1))")
        }
        let stops = takeProfitPlan.compactMap { s -> String? in
            switch s.stopAfter {
            case "breakeven": return "stop to breakeven after TP\(s.target)"
            case "previous_target": return s.target <= 1 ? "stop to breakeven after TP1" : "stop to TP\(s.target - 1) after TP\(s.target)"
            default: return nil
            }
        }
        let said = head.isEmpty ? "Nothing closes early" : head.joined(separator: ", ")
        return stops.isEmpty ? said : said + "; " + stops.joined(separator: ", ")
    }

    /// What the plan does at TP`n`, in words, or nil when it does nothing there.
    public func planAt(_ n: Int) -> String? {
        guard let step = takeProfitPlan.first(where: { $0.target == n }) else { return nil }
        var parts: [String] = []
        if step.closePct > 0 { parts.append("close \(SignalChannel.percent(step.closePct))%") }
        switch step.stopAfter {
        case "breakeven": parts.append("stop to breakeven")
        case "previous_target": parts.append(n <= 1 ? "stop to breakeven" : "stop to TP\(n - 1)")
        default: break
        }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }

    /// 50 → "50", 12.5 → "12.5".
    static func percent(_ v: Double) -> String {
        v == v.rounded() && abs(v) < 1e9 ? String(Int64(v)) : Format.number(v, digits: 1)
    }
}

public struct SignalsState: Decodable, Equatable {
    public var pending: [CorePending] = []
    public var baskets: [SignalBasket] = []
    public var channels: [SignalChannel] = []

    public init() {}
    enum K: String, CodingKey { case pending, baskets, channels }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        pending = try c.value(.pending, [])
        baskets = try c.value(.baskets, [])
        channels = try c.value(.channels, [])
    }
}

public struct SignalSource: Decodable, Equatable {
    public let kind: String
    public let hubId: String?
    public let tenantId: String?
    public let memberId: Int64?
    enum CodingKeys: String, CodingKey {
        case kind, hubId = "hub_id", tenantId = "tenant_id", memberId = "member_id"
    }
    public init(kind: String, hubId: String? = nil, tenantId: String? = nil, memberId: Int64? = nil) {
        self.kind = kind; self.hubId = hubId; self.tenantId = tenantId; self.memberId = memberId
    }
}

public enum SignalHistoryVisibility {
    public static func visible(_ message: SourceMessage, hubEnabled: Bool,
                               current: SignalSource?, entitled: Set<Int64>?) -> Bool {
        guard let source = message.source else { return !hubEnabled || current != nil }
        if source.kind == "private_telegram" { return true }
        guard source.kind == "hub", let current, source == current,
              let entitled else { return false }
        return entitled.contains(message.channelId)
    }
}

/// The message a signal record came from.
public struct SourceMessage: Decodable, Equatable {
    public var source: SignalSource?
    public var channelId: Int64 = 0
    public var channel = ""
    public var messageId: Int64 = 0
    public var replyTo: Int64?
    public var edited = false
    public var atMs: Int64 = 0
    public var text = ""
    public var voice = false

    enum K: String, CodingKey { case source, channel_id, channel, message_id, reply_to, edited, at_ms, text, voice }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        source = try c.optional(.source)
        channelId = try c.value(.channel_id, 0)
        channel = try c.value(.channel, "")
        messageId = try c.value(.message_id, 0)
        replyTo = try c.optional(.reply_to)
        edited = try c.value(.edited, false)
        atMs = try c.value(.at_ms, 0)
        text = try c.value(.text, "")
        voice = try c.value(.voice, false)
    }
}

/// One entry of `/signals/history`: a call as received, and what the desk did
/// with it. `result` is the engine's outcome object, read loosely: it is either
/// a handled outcome (`placed`, `queued`, `managed`, `ignored`, `failed`) or the
/// `uncertain` marker for a message whose processing was interrupted.
public struct SignalRecord: Decodable, Equatable, Identifiable {
    public var id: Int64 = 0
    public var receivedMs: Int64 = 0
    public var message: SourceMessage
    public var result: JSONValue

    enum K: String, CodingKey { case id, received_ms, message, result }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        id = try c.value(.id, 0)
        receivedMs = try c.value(.received_ms, 0)
        message = try c.decode(SourceMessage.self, forKey: .message)
        result = try c.value(.result, .object([:]))
    }

    public var outcome: String { result["outcome"]?.text ?? "" }

    /// The engine's own words for what happened.
    public var detail: String? { (result["summary"] ?? result["reason"] ?? result["what"])?.text }

    /// The engine's words as a sentence, through SignalWords.reason.
    public var reasonText: String? {
        guard let detail else { return nil }
        let sentence = SignalWords.reason(detail)
        return sentence.isEmpty ? nil : sentence
    }

    /// Which lane the record belongs to: Traded, Not traded or Cancelled.
    public var category: SignalCategory {
        let detail = (self.detail ?? "").lowercased()
        if outcome == "withdrawn" || detail.contains("cancel") || detail.contains("replac") { return .cancelled }
        if outcome == "placed" || outcome == "managed" { return .traded }
        return .notTraded
    }

    /// The outcome as a mark and a word ("✓ Traded").
    public var outcomeLabel: String { SignalWords.outcome(outcome) }
}

/// What the desk did with a message, in the glossary's words.
public enum SignalCategory: String, CaseIterable {
    case traded = "Traded"
    case notTraded = "Not traded"
    case cancelled = "Cancelled"
}
