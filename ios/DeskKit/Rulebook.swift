import Foundation

/// One of the trader's own rules as the engine keeps it. The rule itself stays
/// raw JSON, so a kind this app has not heard of is shown and kept whole.
public struct RuleLine: Identifiable {
    public var id: String
    public var rule: [String: Any]
    /// The engine's words for it.
    public var text: String
    /// Until then it changes at once. After that, changes wait 24 hours.
    public var freeUntilMs: Int64
    public var links: [String]
    /// How many steps of the chain have happened, and when they reset.
    public var fired: Int
    public var resetsMs: Int64

    public init(rule: [String: Any], text: String, freeUntilMs: Int64 = 0, links: [String] = [], fired: Int = 0, resetsMs: Int64 = 0) {
        id = RawJSON.text(rule["id"]) ?? ""
        self.rule = rule; self.text = text; self.freeUntilMs = freeUntilMs; self.links = links
        self.fired = fired; self.resetsMs = resetsMs
    }
}

/// A change that is waiting: the rule stays as it is until then.
public struct RulePending: Identifiable, Equatable {
    public var id: String
    public var effectiveMs: Int64
    /// What it becomes; nil when it is coming off.
    public var text: String?
    public var removes: Bool

    public init(id: String, effectiveMs: Int64, text: String?, removes: Bool) {
        self.id = id; self.effectiveMs = effectiveMs; self.text = text; self.removes = removes
    }
}

public struct Rulebook {
    public var rules: [RuleLine]
    public var pending: [RulePending]
    public var nowMs: Int64

    public init(rules: [RuleLine] = [], pending: [RulePending] = [], nowMs: Int64 = 0) {
        self.rules = rules; self.pending = pending; self.nowMs = nowMs
    }

    public static func parse(_ data: Data) throws -> Rulebook {
        let root = try RawJSON.object(data)
        func ms(_ value: Any?) -> Int64 { (value as? NSNumber)?.int64Value ?? 0 }
        let rules: [RuleLine] = RawJSON.list(root["rules"]).compactMap { item in
            guard let line = item as? [String: Any], let rule = line["rule"] as? [String: Any] else { return nil }
            let progress = RawJSON.dict(line["progress"])
            return RuleLine(rule: rule, text: RawJSON.text(line["text"]) ?? "", freeUntilMs: ms(line["free_until_ms"]),
                            links: RawJSON.list(line["links"]).compactMap { $0 as? String },
                            fired: Int(ms(progress["fired"])), resetsMs: ms(progress["resets_ms"]))
        }
        let pending: [RulePending] = RawJSON.list(root["pending"]).compactMap { item in
            guard let change = item as? [String: Any], let id = change["id"] as? String else { return nil }
            return RulePending(id: id, effectiveMs: ms(change["effective_ms"]), text: change["text"] as? String,
                               removes: !(change["to"] is [String: Any]))
        }
        return Rulebook(rules: rules, pending: pending, nowMs: ms(root["now_ms"]))
    }

    public func waiting(_ id: String) -> RulePending? { pending.first { $0.id == id } }
    public func isFree(_ line: RuleLine) -> Bool { line.freeUntilMs > nowMs }
}

/// What the engine made of rules typed in plain English. Nothing is saved yet.
public struct RuleReading {
    public struct Read: Identifiable {
        public var id: Int
        public var sentence: String
        public var rule: [String: Any]
        public var text: String
    }
    public var rules: [Read]
    public var unread: [String]

    public static let longest = 2000

    public static func parse(_ data: Data) throws -> RuleReading {
        let root = try RawJSON.object(data)
        var rules: [Read] = []
        for item in RawJSON.list(root["rules"]) {
            guard let line = item as? [String: Any], let rule = line["rule"] as? [String: Any] else { continue }
            rules.append(Read(id: rules.count, sentence: RawJSON.text(line["sentence"]) ?? "", rule: rule, text: RawJSON.text(line["text"]) ?? ""))
        }
        let unread: [String] = RawJSON.list(root["unread"]).compactMap { item in
            (item as? String) ?? RawJSON.text(RawJSON.dict(item)["sentence"])
        }
        return RuleReading(rules: rules, unread: unread)
    }
}

public enum RuleWords {
    public static let about = "Promises you make to yourself. Every order is checked against them, by hand or automatic. None are set for you."
    public static let none = "None set yet"

    /// "3 h 20 min", rounded up so it never says less than is left.
    public static func left(_ ms: Int64) -> String {
        let minutes = max(1, Int((Double(max(ms, 0)) / 60_000).rounded(.up)))
        let h = minutes / 60, m = minutes % 60
        if h == 0 { return "\(m) min" }
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    public static func pending(_ p: RulePending, nowMs: Int64) -> String {
        "\u{25F7} \(p.removes ? "Comes off" : "Changes") in \(left(p.effectiveMs - nowMs))"
    }

    public static func change(_ line: RuleLine, nowMs: Int64) -> String {
        line.freeUntilMs > nowMs ? "Free to change for \(left(line.freeUntilMs - nowMs)) more" : "Changes take 24 hours"
    }

    public static func problem(_ e: DeskError) -> String {
        if e.status == 404 { return "This engine needs an update before it can keep your rules." }
        return e.detail.isEmpty ? e.error.replacingOccurrences(of: "_", with: " ") : e.detail
    }
}
