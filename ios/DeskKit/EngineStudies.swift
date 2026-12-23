import Foundation

/// One study from the desktop engine's list. `key` is the name every app saves it under.
public struct EngineStudy: Identifiable {
    public var key: String
    public var name: String
    public var about: String
    public var group: String
    /// On the candles, rather than in a pane of its own.
    public var overlay: Bool
    /// Its usual settings, as the engine takes them.
    public var spec: [String: Any]
    /// Offered as a new choice. One that is not is still drawn where it was saved.
    public var listed: Bool
    public var id: String { key }

    /// What can be set, at its usual values.
    public var usual: [String: SettingValue] { spec.filter { $0.key != "kind" }.compactMapValues { SettingValue(json: $0) } }
}

/// What the desktop engine is asked for studies and what it answers
/// (crates/talyon-studies/src/catalogue.rs), turned into what the chart draws.
public enum EngineStudies {
    public static func catalogue(_ text: String) -> [EngineStudy] {
        guard let root = try? RawJSON.object(Data(text.utf8)) else { return [] }
        return RawJSON.list(root["studies"]).compactMap { item in
            let o = RawJSON.dict(item)
            guard let key = o["key"] as? String, StudySettings.isName(key) else { return nil }
            return EngineStudy(key: key, name: (o["name"] as? String) ?? key, about: (o["about"] as? String) ?? "", group: (o["group"] as? String) ?? "",
                               overlay: (o["pane"] as? String) != "sub", spec: RawJSON.dict(o["spec"]), listed: RawJSON.bool(o["listed"]) ?? true)
        }
    }

    public static func request(_ study: EngineStudy, _ settings: StudySettings, bars: [CoreBar]) -> [String: Any] {
        var spec = study.spec
        let usual = study.usual
        for field in settings.fields(study.key, usual: usual) where usual[field.name] != nil && field.value != field.usual { spec[field.name] = field.value.json }
        // Without a kind the engine takes its own usual settings for the name.
        return ["bars": bars.map(\.json), "specs": [spec["kind"] == nil ? ["key": study.key] : spec]]
    }

    public static func read(_ text: String, _ study: EngineStudy, bars: [CoreBar]) throws -> DrawnStudy {
        let root = try RawJSON.object(Data(text.utf8))
        guard let first = RawJSON.list(root["studies"]).first else {
            let why = RawJSON.dict(RawJSON.list(root["failed"]).first)["error"] as? String
            throw ConnectionProblem(why.map { "The engine could not work it out: \($0)." } ?? "The engine did not answer.")
        }
        let o = RawJSON.dict(first)
        var out = DrawnStudy(id: study.key, title: study.name, overlay: (o["pane"] as? String) != "sub")
        let roles = RawJSON.list(o["roles"]).map { ($0 as? String) ?? "main" }
        let flags = RawJSON.list(o["flags"]).map { RawJSON.bool($0) ?? true }
        for (i, raw) in RawJSON.list(o["lines"]).enumerated() {
            let line = RawJSON.dict(raw), name = (line["name"] as? String) ?? study.name
            let values = RawJSON.list(line["values"]).map { RawJSON.number($0) ?? .nan }
            switch roles.indices.contains(i) ? roles[i] : "main" {
            case "histogram": out.lines.append(DrawnLine(name, values, kind: .bars))
            case "trend", "dots":
                // Told apart by the dashes and names of two lines, not by colour alone.
                let kind: DrawnLine.Kind = roles[i] == "dots" ? .dots : .line
                func side(_ up: Bool) -> [Double] { values.enumerated().map { (flags.indices.contains($0.offset) ? flags[$0.offset] : true) == up ? $0.element : .nan } }
                out.lines.append(DrawnLine("Under the price", side(true), kind: kind))
                out.lines.append(DrawnLine("Over the price", side(false), kind: kind))
            case "mark_up": out.marks += marks(values, bars, .below, "\u{25B2}")
            case "mark_down": out.marks += marks(values, bars, .above, "\u{25BC}")
            default: out.lines.append(DrawnLine(name, values))
            }
        }
        out.levels = RawJSON.list(o["levels"]).compactMap { RawJSON.number($0) }.map { DrawnLevel("", $0) }
        out.zones = RawJSON.list(o["boxes"]).compactMap { raw in
            let b = RawJSON.dict(raw)
            guard let from = (b["start_time"] as? NSNumber)?.int64Value, let to = (b["end_time"] as? NSNumber)?.int64Value,
                  let high = RawJSON.number(b["high"]), let low = RawJSON.number(b["low"]) else { return nil }
            return DrawnZone(from: from, to: to, top: high, bottom: low, text: (b["name"] as? String) ?? "", ink: nil)
        }
        let range = RawJSON.list(o["range"]).compactMap { RawJSON.number($0) }
        if range.count == 2, range[0] < range[1] { out.fixed = range[0]...range[1] }
        return out
    }

    private static func marks(_ values: [Double], _ bars: [CoreBar], _ place: DrawnMark.Place, _ glyph: String) -> [DrawnMark] {
        zip(values, bars).filter { $0.0.isFinite }.map { DrawnMark(time: $0.1.time, price: $0.0, place: place, glyph: glyph, text: "", ink: nil) }
    }
}
