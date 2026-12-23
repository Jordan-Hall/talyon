import Foundation

// How one channel's signals are traded, and one trader's own rules on a
// channel where several post. Both are read out of the engine's settings and
// written back key by key, so anything this app does not know stays as it was.

/// Which blocks of the UK day a channel takes new signals in, Monday first.
public enum UKHours {
    public static let blocks = ["00\u{2013}07", "07\u{2013}12", "12\u{2013}17", "17\u{2013}20", "20\u{2013}24"]
    public static let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    static let all = 0b1_1111

    /// Every block when the channel has no hours of its own.
    public static func shown(_ hours: [Int]?) -> [Int] {
        guard let hours, hours.count == 7 else { return Array(repeating: all, count: 7) }
        return hours.map { $0 & all }
    }
    public static func isOn(_ mask: [Int], day: Int, block: Int) -> Bool { mask.indices.contains(day) && (mask[day] >> block) & 1 == 1 }

    /// One block changed. Nil when nothing would be left on.
    public static func flipped(_ mask: [Int], day: Int, block: Int) -> [Int]? {
        guard mask.indices.contains(day) else { return nil }
        var next = mask
        next[day] ^= 1 << block
        return next.allSatisfy { $0 & all == 0 } ? nil : next
    }
    /// What is saved: nothing at all when every block is on.
    public static func saved(_ mask: [Int]) -> [Int]? { mask.allSatisfy { $0 & all == all } ? nil : mask.map { $0 & all } }

    public static func words(_ hours: [Int]?) -> String {
        guard hours != nil else { return "Every hour" }
        let on = shown(hours).map { $0.nonzeroBitCount }.reduce(0, +)
        return "\(on) of \(days.count * blocks.count) blocks, UK time"
    }
}

public struct ChannelRules: Equatable {
    public static func == (a: ChannelRules, b: ChannelRules) -> Bool { RawJSON.same(a.raw, b.raw) }
    /// The channel's own object in the settings.
    private(set) var raw: JSONDoc
    public init(_ raw: JSONDoc) { self.raw = raw }

    /// The keys this app may change.
    static let edited = ["take_profit_plan", "zone_entry", "range_layers", "max_layers", "ladder_layers", "layer_gap_pips", "entry_offset_pips",
                         "layer_weights", "accept_relayers", "min_stop_pips", "risk_pct", "lots_per_100", "lot_rule_max_risk_pct",
                         "after_breakeven", "trail_pips", "trail_r", "close_all_when_too_small", "reversal_guard", "uk_hours"]

    public var name: String { Doc.str(raw["name"]) }
    /// False when the brand turned trailing off for this channel.
    public var trailingAllowed: Bool { !Doc.isFalse(raw["trailing_allowed"]) }

    private func number(_ key: String, _ fallback: Double) -> Double { Doc.num(raw[key], fallback) }
    private func whole(_ key: String, _ fallback: Int) -> Int { Int(Doc.num(raw[key], Double(fallback)).rounded()) }

    public var plan: [TakeProfitStep] {
        get { Doc.docs(raw["take_profit_plan"]).map { TakeProfitStep(target: Int(Doc.num($0["target"], 1)), closePct: Doc.num($0["close_pct"]), stopAfter: Doc.has($0, "stop_after") ? Doc.str($0["stop_after"]) : "keep") } }
        set { raw["take_profit_plan"] = newValue.map { ["target": $0.target, "close_pct": $0.closePct, "stop_after": $0.stopAfter] as [String: Any] } }
    }
    public var zoneEntry: String { get { Doc.has(raw, "zone_entry") ? Doc.str(raw["zone_entry"]) : "middle" } set { raw["zone_entry"] = newValue } }
    public var layers: Int { get { whole("range_layers", 1) } set { raw["range_layers"] = newValue } }
    public var maxLayers: Int { get { whole("max_layers", 6) } set { raw["max_layers"] = newValue } }
    public var ladder: Int { get { whole("ladder_layers", 0) } set { raw["ladder_layers"] = newValue } }
    /// 0 keeps the channel's own spacing.
    public var gapPips: Double { get { number("layer_gap_pips", 0) } set { raw["layer_gap_pips"] = newValue } }
    public var offsetPips: Double { get { number("entry_offset_pips", 0) } set { raw["entry_offset_pips"] = newValue } }
    public var weights: [Double] { get { RawJSON.list(raw["layer_weights"]).compactMap { RawJSON.number($0) } } set { raw["layer_weights"] = newValue } }
    public var addsLayers: Bool { get { !Doc.isFalse(raw["accept_relayers"]) } set { raw["accept_relayers"] = newValue } }
    /// 0 keeps the channel's stop.
    public var minStopPips: Double { get { number("min_stop_pips", 0) } set { raw["min_stop_pips"] = newValue } }
    public var riskPct: Double { get { number("risk_pct", 0.5) } set { raw["risk_pct"] = newValue } }
    public var lotsPer100: Double { get { number("lots_per_100", 0.01) } set { raw["lots_per_100"] = newValue } }
    public var maxRiskPct: Double { get { number("lot_rule_max_risk_pct", 5) } set { raw["lot_rule_max_risk_pct"] = newValue } }
    /// Sized by a percent of the account, not by a lot size.
    public var byRisk: Bool {
        get { lotsPer100 <= 0 }
        set { if newValue != byRisk { lotsPer100 = newValue ? 0 : 0.01 } }
    }
    /// "hold", "trail" or "bank_half_then_trail".
    public var afterBreakeven: String { get { Doc.has(raw, "after_breakeven") ? Doc.str(raw["after_breakeven"]) : "hold" } set { raw["after_breakeven"] = newValue } }
    public var trailPips: Double { get { number("trail_pips", 30) } set { raw["trail_pips"] = newValue } }
    public var trailR: Double { get { number("trail_r", 0) } set { raw["trail_r"] = newValue } }
    public var closesSmall: Bool { get { Doc.isTrue(raw["close_all_when_too_small"]) } set { raw["close_all_when_too_small"] = newValue } }

    private var exit: JSONDoc { get { Doc.obj(raw["exit"]) } set { raw["exit"] = newValue } }
    /// The target the broker holds on what is left; 0 is none.
    public var brokerTarget: Int { get { Int(Doc.num(exit["broker_target"], 2)) } set { exit["broker_target"] = newValue } }
    public var onePerLayer: Bool { Doc.isTrue(exit["stagger_targets"]) }
    public var stepsUp: Bool { get { !Doc.isFalse(exit["ladder"]) } set { exit["ladder"] = newValue } }
    public var lockPips: Double {
        get { Doc.num(exit["lock_at_first_pips"]) }
        set { exit["lock_at_first_pips"] = newValue > 0 ? newValue as Any : NSNull() }
    }

    /// Nil follows the account's setting.
    public var guardRule: ReversalGuard? {
        get { Doc.has(raw, "reversal_guard") ? ReversalGuard(Doc.obj(raw["reversal_guard"])) : nil }
        set {
            guard let newValue, let d = try? RawJSON.object(newValue.body()) else { raw["reversal_guard"] = nil; return }
            raw["reversal_guard"] = Doc.obj(raw["reversal_guard"]).merging(d) { $1 }
        }
    }
    /// Nil is every hour.
    public var hours: [Int]? {
        get { Doc.has(raw, "uk_hours") ? RawJSON.list(raw["uk_hours"]).map { Int(Doc.num($0)) } : nil }
        set { raw["uk_hours"] = newValue }
    }

    public var planTotal: Double { plan.reduce(0) { $0 + $1.closePct } }

    /// What the engine would refuse, in words.
    public var problem: String? {
        var before = 0
        for (i, s) in plan.enumerated() {
            if s.target < 1 { return "Step \(i + 1): the target must be TP1 or later." }
            if s.target <= before { return "Step \(i + 1): each step must be at a later target than the one before." }
            if !(0...100).contains(s.closePct) { return "Step \(i + 1): close between 0% and 100%." }
            before = s.target
        }
        if planTotal > 100 + 1e-9 { return "The steps close \(Format.volume(planTotal))% in all. The most is 100%." }
        if !plan.isEmpty && onePerLayer { return "This channel closes one layer at each target, so it cannot have steps too." }
        if !(1...20).contains(layers) || !(1...20).contains(maxLayers) { return "Layers must be between 1 and 20." }
        if ladder < 0 || ladder > 20 { return "Layers behind a single entry must be between 0 and 20." }
        if gapPips < 0 || offsetPips < 0 { return "Spacing and pips better cannot be below 0." }
        if minStopPips < 0 { return "The smallest stop cannot be below 0." }
        if byRisk && !(riskPct > 0 && riskPct <= 100) { return "Risk on each trade idea is above 0% and at most 100%." }
        if !byRisk && !(maxRiskPct > 0 && maxRiskPct <= 100) { return "The most to risk is above 0% and at most 100%." }
        if weights.contains(where: { $0 <= 0 }) { return "Every layer size must be above 0." }
        if trailPips < 0 || trailR < 0 { return "The trail distance cannot be below 0." }
        if afterBreakeven != "hold" && trailPips <= 0 && trailR <= 0 { return "Set how far behind the stop trails." }
        if let hours, hours.count != 7 || hours.allSatisfy({ $0 & UKHours.all == 0 }) { return "Leave at least one block of hours on." }
        return guardRule?.problem
    }

    /// The channel as the rest of the app reads it.
    var channel: SignalChannel {
        SignalChannel(id: 0, name: name, takeProfitPlan: plan, exit: ChannelExit(brokerTarget: brokerTarget, staggerTargets: onePerLayer))
    }
    public var exitWords: String { channel.rulesSummary + "." }
    public var entryWords: String {
        let zone = zoneEntry == "near_edge" ? "near edge" : zoneEntry == "far_edge" ? "far edge" : "middle"
        let first = layers <= 1 ? "One entry at the \(zone) of a zone" : "\(layers) layers across a zone"
        let space = layers <= 1 && ladder == 0 ? "" : gapPips > 0 ? ", \(Format.volume(gapPips)) pips apart" : ", spaced as the channel says"
        let better = offsetPips > 0 ? ", \(Format.volume(offsetPips)) pips better" : ""
        return "\(first)\(space)\(better). Up to \(maxLayers) in one trade."
    }
    public var sizeWords: String {
        byRisk ? "Risks \(Format.volume(riskPct))% of the account on each trade idea."
            : "\(Format.volume(lotsPer100)) lots per 100 of balance, at most \(Format.volume(maxRiskPct))% at risk."
    }
}

/// One trader's own rules on a channel. What is not set follows the channel.
public struct TraderRules: Equatable {
    public static func == (a: TraderRules, b: TraderRules) -> Bool { RawJSON.same(a.raw, b.raw) }
    private(set) var raw: JSONDoc
    public init(_ raw: JSONDoc = [:]) { self.raw = raw }
    public var isEmpty: Bool { raw.isEmpty }

    private func inner(_ key: String, _ name: String) -> Any? { Doc.obj(raw[key])[name] }
    /// An object with nothing left in it goes.
    private mutating func set(_ key: String, _ name: String, _ value: Any?) {
        var d = Doc.obj(raw[key])
        d[name] = value
        raw[key] = d.isEmpty ? nil : d as Any
    }
    private func text(_ key: String) -> String? { Doc.str(raw[key]).isEmpty ? nil : Doc.str(raw[key]) }

    /// "edge", "middle", "far" or "split".
    public var entry: String? { get { text("zone_entry") } set { raw["zone_entry"] = newValue } }
    public var layers: Int {
        get { Int(Doc.num(inner("layers", "count"))) }
        set { if newValue > 0 { set("layers", "count", newValue) } else { raw["layers"] = nil } }
    }
    public var gapPips: Double { get { Doc.num(inner("layers", "spacing_pips")) } set { if layers > 0 { set("layers", "spacing_pips", newValue > 0 ? newValue : nil) } } }
    public var maxStopPips: Double { get { Doc.num(raw["max_stop_pips"]) } set { raw["max_stop_pips"] = newValue > 0 ? newValue as Any : nil } }
    public var breakevenAtFirst: Bool? { get { RawJSON.bool(inner("breakeven", "at_tp1")) } set { set("breakeven", "at_tp1", newValue) } }
    public var breakevenPips: Double { get { Doc.num(inner("breakeven", "at_pips")) } set { set("breakeven", "at_pips", newValue > 0 ? newValue : nil) } }
    private var partials: [JSONDoc] { Doc.docs(inner("exit", "partials")) }
    /// How much closes at TP1. Later steps stay as they are.
    public var firstClosePct: Double {
        get { Doc.num(partials.first { Doc.num($0["target"], 1) == 1 }?["close_pct"]) }
        set {
            let later = partials.filter { Doc.num($0["target"], 1) != 1 }
            let next = (newValue > 0 ? [["target": 1, "close_pct": newValue] as [String: Any]] : []) + later
            set("exit", "partials", next.isEmpty ? nil : next)
        }
    }
    /// "last_target", "ladder" or "trail".
    public var runner: String? {
        get { let r = Doc.str(inner("exit", "runner")); return r.isEmpty ? nil : r }
        set { set("exit", "runner", newValue); if newValue != "trail" { set("exit", "trail_pips", nil) } }
    }
    public var trailPips: Double { get { Doc.num(inner("exit", "trail_pips")) } set { set("exit", "trail_pips", newValue > 0 ? newValue : nil) } }
    public var follows: Bool? { get { RawJSON.bool(raw["follow_management"]) } set { raw["follow_management"] = newValue } }
    public var layersWhenTold: Bool? { get { RawJSON.bool(raw["layer_only_when_told"]) } set { raw["layer_only_when_told"] = newValue } }
    public var closesWorstFirst: Bool? { get { RawJSON.bool(raw["close_worst_first"]) } set { raw["close_worst_first"] = newValue } }
    public var restLosses: Int {
        get { Int(Doc.num(inner("cool_off", "losses"))) }
        set {
            guard newValue > 0 else { raw["cool_off"] = nil; return }
            set("cool_off", "losses", newValue)
            if restHours <= 0 { set("cool_off", "hours", 3) }
        }
    }
    public var restHours: Double { get { Doc.num(inner("cool_off", "hours")) } set { if restLosses > 0 { set("cool_off", "hours", newValue) } } }
    public var mostADay: Int { get { Int(Doc.num(raw["max_trades_per_day"])) } set { raw["max_trades_per_day"] = newValue > 0 ? newValue as Any : nil } }
    /// UK hours, start and end. Nil is any time.
    public var session: (from: Int, to: Int)? {
        get { Doc.has(raw, "session") ? (from: Int(Doc.num(inner("session", "start_hour"))), to: Int(Doc.num(inner("session", "end_hour")))) : nil }
        set {
            guard let newValue else { raw["session"] = nil; return }
            set("session", "start_hour", newValue.from); set("session", "end_hour", newValue.to)
        }
    }

    public var problem: String? {
        if layers < 0 || layers > 20 { return "Layers must be between 1 and 20, or 0 for the channel\u{2019}s." }
        if firstClosePct < 0 || firstClosePct > 100 { return "Close between 0% and 100% at TP1." }
        if partials.reduce(0, { $0 + Doc.num($1["close_pct"]) }) > 100 + 1e-9 { return "The steps close more than 100% in all." }
        if restLosses > 0 && !(restHours > 0 && restHours <= 168) { return "Hours away must be above 0 and at most 168, a week." }
        if let s = session, !(0...23).contains(s.from) || !(1...24).contains(s.to) || s.from == s.to { return "Hours start from 0 to 23, end from 1 to 24, and are not the same." }
        return mostADay > 100 ? "The most trades a day is 100." : nil
    }

    /// Each rule in a few words; empty when all follow the channel.
    public var words: [String] {
        var out: [String] = []
        if let entry {
            out.append(entry == "split" ? "Two limits, one at each edge of the zone" : entry.hasPrefix("far") ? "Limit at the far edge of the zone"
                       : entry.hasSuffix("edge") ? "Limit at the near edge of the zone" : "Limit at the middle of the zone")
        }
        if layers == 1 { out.append("One entry") }
        if layers > 1 { out.append("\(layers) layers, " + (gapPips > 0 ? "\(Format.volume(gapPips)) pips apart" : "spaced as the channel says")) }
        if maxStopPips > 0 { out.append("Stop at most \(Format.volume(maxStopPips)) pips") }
        if breakevenAtFirst == true || breakevenPips > 0 {
            out.append("Stop to entry " + [breakevenAtFirst == true ? "at TP1" : nil, breakevenPips > 0 ? "at +\(Format.volume(breakevenPips)) pips" : nil].compactMap { $0 }.joined(separator: " or "))
        }
        for p in partials where Doc.num(p["close_pct"]) > 0 { out.append("\(Format.volume(Doc.num(p["close_pct"])))% closed at TP\(Int(Doc.num(p["target"], 1)))") }
        switch runner {
        case "last_target"?: out.append("What is left goes to the last target")
        case "ladder"?: out.append("What is left goes to the last target, the stop stepping up behind each one")
        case "trail"?: out.append("What is left has no target: the stop trails" + (trailPips > 0 ? " \(Format.volume(trailPips)) pips behind" : ""))
        default: break
        }
        if let follows { out.append(follows ? "The trader\u{2019}s updates are followed" : "The trader\u{2019}s updates are ignored") }
        if layersWhenTold == true { out.append("Adds only when told to") }
        if let s = session { out.append(String(format: "Only %02d:00 to %02d:00, UK time", s.from, s.to % 24)) }
        if mostADay > 0 { out.append("At most \(mostADay) \(mostADay == 1 ? "trade" : "trades") a day") }
        if closesWorstFirst == true { out.append("Closes the worst entry first") }
        if restLosses > 0 { out.append("Rests \(Format.volume(restHours)) hours after \(restLosses) \(restLosses == 1 ? "loss" : "losses") in a row") }
        if Doc.num(raw["pending_ttl_minutes"]) > 0 { out.append("An order waits \(Format.volume(Doc.num(raw["pending_ttl_minutes"]))) minutes at most") }
        return out
    }
}

/// Who a channel follows on this engine.
public struct ChannelFollow: Equatable {
    public var mode = "off"
    /// The traders it follows. Empty is every trader there.
    public var sources: [String] = []
    var rules: [String: TraderRules] = [:]
    public var on: Bool { mode != "off" }
    public init(mode: String = "off", sources: [String] = []) { self.mode = mode; self.sources = sources }

    /// Whether a call by this trader is traded now; nil is the channel's only one.
    public func follows(_ source: String?) -> Bool { on && (source == nil || sources.isEmpty || sources.contains { $0.lowercased() == source?.lowercased() }) }
    public func rules(for source: String?) -> TraderRules? { source.flatMap { s in rules.first { $0.key.lowercased() == s.lowercased() }?.value } }

    static func read(_ c: JSONDoc) -> ChannelFollow {
        var f = ChannelFollow(mode: Doc.has(c, "mode") ? Doc.str(c["mode"]) : "off", sources: Doc.words(c["sources"]).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty })
        f.rules = Doc.obj(c["source_rules"]).compactMapValues { ($0 as? JSONDoc).map { TraderRules($0) } }
        return f
    }

    public enum Change: Equatable {
        case none
        /// The channel stays on; it follows exactly these.
        case follow([String])
        /// The channel is Off: Ask me or Auto is chosen next. Nil leaves its list.
        case choose([String]?)
        /// Nobody is left, so the channel goes Off.
        case off
    }

    /// What turning one trader on or off does. `known` are the channel's
    /// traders, for one that follows everyone.
    public func turning(_ source: String?, on want: Bool, known: [String]) -> Change {
        if want == follows(source) { return .none }
        guard let source else { return want ? .choose(nil) : .off }
        if want { return on ? .follow(sources + [source]) : .choose([source]) }
        var seen = Set<String>()
        let from = sources.isEmpty ? known.filter { !$0.isEmpty && seen.insert($0.lowercased()).inserted } : sources
        let rest = from.filter { $0.lowercased() != source.lowercased() }
        // Never an empty list: to the engine that is every trader.
        return rest.isEmpty ? .off : .follow(rest)
    }
}

extension SettingsJSON {
    static func channelId(_ c: JSONDoc) -> Int64 { (c["id"] as? NSNumber)?.int64Value ?? 0 }

    /// The settings with one channel changed and everything else as it came.
    static func editing(_ settings: JSONDoc, channel id: Int64, _ change: (inout JSONDoc) -> Void) throws -> JSONDoc {
        guard var channels = settings["signal_channels"] as? [JSONDoc], let i = channels.firstIndex(where: { channelId($0) == id }) else {
            throw ConnectionProblem("This channel is no longer on the engine. Refresh and try again.")
        }
        change(&channels[i])
        return Doc.with(settings, "signal_channels", channels)
    }

    static func saving(_ rules: ChannelRules, to id: Int64, in settings: JSONDoc) throws -> JSONDoc {
        try editing(settings, channel: id) { c in
            for key in ChannelRules.edited { c[key] = rules.raw[key] }
            var exit = Doc.obj(c["exit"])
            let new = Doc.obj(rules.raw["exit"])
            for key in ["broker_target", "ladder", "lock_at_first_pips"] { if let v = new[key] { exit[key] = v } }
            c["exit"] = exit
        }
    }

    static func saving(_ rules: TraderRules?, of source: String, to id: Int64, in settings: JSONDoc) throws -> JSONDoc {
        try editing(settings, channel: id) { c in
            var all = Doc.obj(c["source_rules"])
            let key = all.keys.first { $0.lowercased() == source.lowercased() } ?? source
            all[key] = rules.flatMap { $0.isEmpty ? nil : $0.raw as Any }
            c["source_rules"] = all.isEmpty ? nil : all as Any
        }
    }

    static func adding(channel id: Int64, name: String, to settings: JSONDoc) -> JSONDoc {
        let channels = Doc.docs(settings["signal_channels"])
        guard !channels.contains(where: { channelId($0) == id }) else { return settings }
        return Doc.with(settings, "signal_channels", channels + [["id": id, "name": name, "mode": "off"] as [String: Any]])
    }
}

extension DeskClient {
    private static func channel(_ settings: JSONDoc, _ id: Int64) -> JSONDoc? { Doc.docs(settings["signal_channels"]).first { SettingsJSON.channelId($0) == id } }

    public func channelRules(_ id: Int64) async throws -> ChannelRules {
        guard let c = Self.channel(try await settings(), id) else { throw ConnectionProblem("This channel is no longer on the engine.") }
        return ChannelRules(c)
    }
    /// Answers with the rules as the engine kept them.
    public func saveChannelRules(_ rules: ChannelRules, id: Int64) async throws -> ChannelRules {
        let kept = try await saveSettings(try SettingsJSON.saving(rules, to: id, in: try await settings()))
        return Self.channel(kept, id).map { ChannelRules($0) } ?? rules
    }

    public func channelFollows() async throws -> [Int64: ChannelFollow] {
        Dictionary(Doc.docs(try await settings()["signal_channels"]).map { (SettingsJSON.channelId($0), ChannelFollow.read($0)) }, uniquingKeysWith: { a, _ in a })
    }
    /// An engine that cannot follow single traders drops the list: said, not passed off as done.
    public func setChannelSources(_ id: Int64, _ sources: [String]) async throws {
        let kept = try await saveSettings(try SettingsJSON.editing(try await settings(), channel: id) { $0["sources"] = sources })
        let now = Self.channel(kept, id).map { ChannelFollow.read($0) }
        guard Set((now?.sources ?? []).map { $0.lowercased() }) == Set(sources.map { $0.lowercased() }) else {
            throw ConnectionProblem("This engine cannot follow single traders in a channel yet. Update it, then try again.")
        }
    }
    public func setTraderRules(_ id: Int64, source: String, _ rules: TraderRules?) async throws {
        let kept = try await saveSettings(try SettingsJSON.saving(rules, of: source, to: id, in: try await settings()))
        guard let rules, !rules.isEmpty else { return }
        guard Self.channel(kept, id).map({ ChannelFollow.read($0) })?.rules(for: source) != nil else {
            throw ConnectionProblem("This engine cannot keep a trader\u{2019}s rules yet. Update it, then try again.")
        }
    }
    /// Puts a Telegram chat on the engine, Off.
    public func addChannel(_ id: Int64, name: String) async throws {
        let now = try await settings()
        guard Self.channel(now, id) == nil else { return }
        _ = try await saveSettings(SettingsJSON.adding(channel: id, name: name, to: now))
    }
}
