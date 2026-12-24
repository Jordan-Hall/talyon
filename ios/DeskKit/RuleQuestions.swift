import Foundation

/// The engine's next question about a rule sentence it could not read. It says
/// what to ask; nothing is saved until the trader adds the rule it reads back.
public enum RuleQuestion {
    public struct Option: Identifiable {
        public var id: Int
        public var label, group: String
        public var likely: Bool
        /// What to answer with, as the engine sent it.
        public var value: Any
    }
    /// One tap answers it. `key` is the answer it fills in.
    case pick(String, key: String, [Option], other: String?)
    case number(String, unit: String, min: Double, max: Double, choices: [Double])
    case markets(String, [String])
    case when(String)
    case confirm(rule: JSONDoc, words: String)
    case refuse(String)

    public static let failed = "That could not be worked out just now. Try again, or add the rule with the form."
    public static let who: [(String, String)] = [("all", "All my trades"), ("own", "Trades I place by hand"), ("auto", "Signals and strategies")]

    public static func parse(_ data: Data) -> RuleQuestion {
        guard let d = try? RawJSON.object(data) else { return .refuse(failed) }
        let question = Doc.str(d["question"])
        func options(_ value: String, _ words: (JSONDoc) -> String) -> [Option] {
            Doc.docs(d["options"]).enumerated().compactMap { i, o in
                guard Doc.has(o, value), let v = o[value] else { return nil }
                return Option(id: i, label: words(o), group: Doc.str(o["group"]), likely: Doc.isTrue(o["likely"]), value: v)
            }
        }
        func pick(_ key: String, _ list: [Option], other: String? = nil) -> RuleQuestion { list.isEmpty ? .refuse(failed) : .pick(question, key: key, list, other: other) }
        switch Doc.str(d["step"]) {
        case "ask_kind":
            let other = Doc.str(d["other_label"])
            return pick("metric", options("metric") { o in RawJSON.text(o["label"]) ?? Doc.str(o["metric"]) }, other: other.isEmpty ? "Something else" : other)
        case "ask_value":
            guard let low = RawJSON.number(d["min"]), let high = RawJSON.number(d["max"]) else { return .refuse(failed) }
            return .number(question, unit: Doc.str(d["unit"]), min: low, max: high, choices: RawJSON.list(d["choices"]).compactMap { RawJSON.number($0) })
        case "ask_markets": return .markets(question, Doc.words(d["options"]))
        case "ask_when": return .when(question)
        case "ask_who": return pick("who", who.enumerated().map { Option(id: $0.offset, label: $0.element.1, group: "", likely: false, value: $0.element.0) })
        case "ask_action": return pick("action", options("action") { o in RawJSON.text(o["label"]) ?? actionWords(o["action"]) })
        case "ask_same_day": return pick("same_day", options("same_day") { o in RawJSON.text(o["label"]) ?? (Doc.isTrue(o["same_day"]) ? "Same day" : "Any time") })
        case "confirm":
            let rule = Doc.obj(d["rule"]), words = Doc.str(d["read_back"])
            return rule.isEmpty || words.trimmed.isEmpty ? .refuse(failed) : .confirm(rule: rule, words: words)
        case "refuse":
            let message = Doc.str(d["message"])
            return .refuse(message.trimmed.isEmpty ? failed : message)
        default: return .refuse(failed)
        }
    }

    static func actionWords(_ action: Any?) -> String {
        switch Doc.str(action) {
        case "refuse": return "Refuse new trades"
        case "stop_for_day": return "Stop me for the day"
        case "close_trades": return "Close all trades"
        default:
            if let minutes = RawJSON.number(Doc.obj(action)["pause_minutes"]) { return "Pause for \(Format.volume(minutes)) minutes" }
            return "Do it"
        }
    }

    /// Why a typed number will not do, or nil. The engine checks it again.
    public static func problem(_ text: String, min: Double, max: Double) -> String? {
        let t = text.trimmed, bare = t.hasSuffix("%") ? String(t.dropLast()).trimmed : t
        guard let v = Double(bare), v.isFinite else { return "Type a number, like \(Format.volume(Swift.max(min, 1)))." }
        return abs(v) < min || abs(v) > max ? "Use a number from \(Format.volume(min)) to \(Format.volume(max))." : nil
    }

    /// The answers for a set of days and hours. No days is every day.
    public static func when(days: [Int], from: String, to: String, zone: String) -> (answers: JSONDoc, words: String) {
        var out: JSONDoc = ["days": days.sorted()]
        var said = days.isEmpty ? "Every day" : days.sorted() == [1, 2, 3, 4, 5] ? "Weekdays" : days.sorted().map { RuleDraft.dayNames[$0 - 1] }.joined(separator: ", ")
        if !from.trimmed.isEmpty, !to.trimmed.isEmpty {
            out["hours"] = ["from": from.trimmed, "to": to.trimmed, "zone": zone] as JSONDoc
            said += ", \(from.trimmed) to \(to.trimmed) \(RuleDraft.zones.first { $0.value == zone }?.label ?? "")"
        }
        return (out, said)
    }
}

extension DeskClient {
    public func askAboutRule(_ sentence: String, answers: JSONDoc) async throws -> RuleQuestion {
        RuleQuestion.parse(try await call(request("/rulebook/clarify", method: "POST", body: try RawJSON.data(["sentence": sentence, "answers": answers] as [String: Any]))))
    }
}
