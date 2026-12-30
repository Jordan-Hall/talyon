import Foundation

/// A chart kept under a name, in the shape every app saves
/// (web/src/chart/workspace.ts). What this app does not know about it is kept.
public struct ChartView: Equatable, Identifiable {
    public var id: String
    public var name: String
    public var symbol: String
    public var timeframe: String
    /// The view as it was saved.
    private var raw: [String: Any]

    static let timeframes: Set<String> = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"]

    public static func parse(_ value: Any?) -> ChartView? {
        guard let o = value as? [String: Any] else { return nil }
        func text(_ key: String) -> String { ((o[key] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
        guard !text("id").isEmpty, !text("name").isEmpty else { return nil }
        let tf = text("timeframe").uppercased()
        return ChartView(id: text("id"), name: text("name"), symbol: text("symbol").isEmpty ? "XAUUSD" : text("symbol"),
                         timeframe: timeframes.contains(tf) || tf == "W1" ? tf : "M15", raw: o)
    }

    /// The chart as it is now. `over` is the view it takes the place of.
    public static func of(_ c: LiveChart, name: String, symbol: String, timeframe: String, nowMs: Int64, over old: ChartView? = nil) -> ChartView {
        var o = old?.raw ?? [:]
        o["style"] = c.style.rawValue
        o["scaleMode"] = c.scale.rawValue
        o["overlays"] = Dictionary(uniqueKeysWithValues: OwnStudies.overlays.map { ($0, c.overlays.contains($0)) })
        o["oscPane"] = c.pane.isEmpty ? "none" : c.pane
        o["volumeDock"] = c.volume
        o["volumeBox"] = c.volumeBox.map { $0.json as Any } ?? NSNull()
        o["studyBoxes"] = c.studyBoxes.mapValues(\.json)
        o["drawings"] = c.drawn(on: symbol).suffix(120).map(\.json)
        o["studies"] = c.studies
        o["studySettings"] = c.settings.json
        o["hidden"] = c.hidden.sorted()
        o["pineScripts"] = c.scripts.map(\.json)
        o["pine_scripts"] = nil
        o["updatedMs"] = nowMs
        return ChartView(id: old?.id ?? "v-\(nowMs)", name: name, symbol: symbol, timeframe: timeframe, raw: o)
    }

    public var json: [String: Any] {
        var o = raw
        o["id"] = id; o["name"] = name; o["symbol"] = symbol; o["timeframe"] = timeframe
        return o
    }

    public static func == (a: ChartView, b: ChartView) -> Bool {
        a.id == b.id && a.name == b.name && a.symbol == b.symbol && a.timeframe == b.timeframe && RawJSON.same(a.json, b.json)
    }

    /// The code in a link to a shared chart, or the code by itself.
    public static func slug(_ text: String) -> String? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        // The web keeps its pages after a #, so the question can be on either side of it.
        let code = text.components(separatedBy: "view=").dropFirst().first.map { String($0.prefix { $0 != "&" && $0 != "#" }) } ?? text
        guard !code.isEmpty, code.count <= 120, code.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }) else { return nil }
        return code
    }

    /// A chart somebody shared, as a view of one's own. Theirs stays as it is.
    public static func shared(_ data: Data, nowMs: Int64) throws -> (view: ChartView, owner: String) {
        let o = try RawJSON.object(data)
        guard var raw = o["view"] as? [String: Any], !raw.isEmpty else {
            throw ConnectionProblem("That shared chart could not be read.")
        }
        raw["id"] = "v-\(nowMs)"
        if let title = RawJSON.text(o["title"]), !title.isEmpty { raw["name"] = title }
        guard let view = ChartView.parse(raw) else { throw ConnectionProblem("That shared chart could not be read.") }
        return (view, RawJSON.text(o["owner_name"]).flatMap { $0.isEmpty ? nil : $0 } ?? "a member")
    }

    public func named(_ name: String) -> ChartView { var next = self; next.name = name; return next }

    /// `now` looking the way this view does. Scripts that are taken off go on
    /// the shelf, and drawings that are not in the view stay on their market.
    public func opened(over now: LiveChart) -> LiveChart {
        var c = now
        c.style = (raw["style"] as? String).flatMap(ChartStyle.init(rawValue:)) ?? .candles
        c.scale = (raw["scaleMode"] as? String).flatMap(ScaleMode.init(rawValue:)) ?? .linear
        let on = RawJSON.dict(raw["overlays"]), usual = LiveChart().overlays
        c.overlays = Set(OwnStudies.overlays.filter { RawJSON.bool(on[$0]) ?? usual.contains($0) })
        let pane = (raw["oscPane"] as? String) ?? ""
        c.pane = OwnStudies.panes.contains(pane) ? pane : ""
        let dock = (raw["volumeDock"] as? String) ?? ""
        c.volume = ["right", "left", "bottom", "off"].contains(dock) ? dock : "right"
        c.volumeBox = ChartBox.parse(raw["volumeBox"])
        c.studyBoxes = [:]
        for (key, box) in RawJSON.dict(raw["studyBoxes"]) where StudySettings.isName(key) { c.studyBoxes[key] = ChartBox.parse(box) }
        c.settings = StudySettings.parse(raw["studySettings"])
        // Views from before these were kept leave them as they are.
        if raw["studies"] is [Any] { c.studies = RawJSON.list(raw["studies"]).compactMap { $0 as? String }.filter(StudySettings.isName) }
        if raw["hidden"] is [Any] { c.hidden = Set(RawJSON.list(raw["hidden"]).compactMap { $0 as? String }) }
        if let list = (raw["pineScripts"] ?? raw["pine_scripts"]) as? [Any] {
            let scripts = list.compactMap(ChartScript.parse), ids = Set(scripts.map(\.id))
            for script in c.scripts where !ids.contains(script.id) { c.takeOff(script: script.id) }
            for script in scripts {
                let enabled = script.enabled
                c.putOn(script)
                if !enabled, let i = c.scripts.firstIndex(where: { $0.id == script.id }) { c.scripts[i].enabled = false }
            }
        }
        for d in RawJSON.list(raw["drawings"]).compactMap(ChartMarking.parse) { c.draw(d, on: symbol) }
        c.viewId = id
        return c
    }

    /// "EMA 20, SuperTrend, 2 studies, 3 drawings"
    public var about: String {
        let settings = StudySettings.parse(raw["studySettings"])
        var parts: [String] = []
        let on = RawJSON.dict(raw["overlays"]), usual = LiveChart().overlays
        for key in OwnStudies.overlays where key != "levels" && (RawJSON.bool(on[key]) ?? usual.contains(key)) { parts.append(settings.name(key)) }
        if let pane = raw["oscPane"] as? String, OwnStudies.panes.contains(pane) { parts.append(settings.name(pane)) }
        func count(_ n: Int, _ one: String, _ many: String) { if n > 0 { parts.append("\(n) \(n == 1 ? one : many)") } }
        count(RawJSON.list(raw["studies"]).count, "study", "studies")
        count(RawJSON.list(raw["pineScripts"] ?? raw["pine_scripts"]).count, "script", "scripts")
        count(RawJSON.list(raw["drawings"]).count, "drawing", "drawings")
        return parts.isEmpty ? "Only candles" : parts.joined(separator: ", ")
    }
}
