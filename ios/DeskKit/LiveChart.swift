import Foundation

/// A script on the chart, or put aside, as every app saves it.
public struct ChartScript: Equatable, Identifiable {
    public var id: String
    public var title: String
    public var source: String
    public var enabled: Bool
    public var overlay: Bool
    /// The member's own values for the script's inputs, and anything else saved with it.
    public var raw: [String: Any]

    public init(id: String = UUID().uuidString.lowercased(), title: String, source: String, enabled: Bool = true, overlay: Bool = true, inputs: [String: Any] = [:]) {
        self.id = id; self.title = title; self.source = source; self.enabled = enabled; self.overlay = overlay
        raw = ["inputs": inputs]
    }

    public var inputs: [String: Any] {
        get { RawJSON.dict(raw["inputs"]) }
        set { raw["inputs"] = newValue }
    }

    public static func parse(_ value: Any?) -> ChartScript? {
        guard let o = value as? [String: Any], let id = o["id"] as? String, !id.isEmpty, let source = o["source"] as? String else { return nil }
        var s = ChartScript(id: id, title: (o["title"] as? String) ?? "Script", source: source,
                            enabled: RawJSON.bool(o["enabled"]) ?? true, overlay: RawJSON.bool(o["overlay"]) ?? true)
        s.raw = o
        s.raw["inputs"] = RawJSON.dict(o["inputs"])
        return s
    }

    public var json: [String: Any] {
        var o = raw
        o["id"] = id; o["title"] = title; o["source"] = source; o["enabled"] = enabled; o["overlay"] = overlay
        return o
    }

    public static func == (a: ChartScript, b: ChartScript) -> Bool { RawJSON.same(a.json, b.json) }
}

public enum TradeBarPlace: String, CaseIterable {
    case top, bottom, chart, hidden
    public var label: String {
        switch self {
        case .top: return "Top"
        case .bottom: return "Bottom"
        case .chart: return "On the chart"
        case .hidden: return "Hidden"
        }
    }
}

/// What the Layout sheet can turn off.
public enum ChartShown: String, CaseIterable {
    case switches, tools, trades, alerts, drawings, quotes, grid, countdown, crosshair

    /// The ones this app draws; the rest are kept for the other apps.
    public static let here: [ChartShown] = [.tools, .trades, .alerts, .drawings, .quotes, .grid, .countdown, .crosshair]

    public var label: String {
        switch self {
        case .switches: return "Row of switches"
        case .tools: return "Drawing tools"
        case .trades: return "My trades and orders"
        case .alerts: return "My alerts"
        case .drawings: return "My drawings"
        case .quotes: return "Bid and ask lines"
        case .grid: return "Grid"
        case .countdown: return "Time left on the candle"
        case .crosshair: return "Crosshair"
        }
    }
}

/// The chart as it is right now, in the chart-workspace keys every app shares
/// (web/src/chart/liveChart.ts). Reading takes only what this app draws;
/// writing changes only what differs, over whatever another device has saved.
public struct LiveChart: Equatable {
    /// On the candles: ema20, ema50, ema200, sma20, bollinger, vwap, supertrend, levels.
    public var overlays: Set<String> = ["ema20", "levels"]
    /// "", "rsi", "macd" or "atr".
    public var pane = ""
    /// "right", "left", "bottom" or "off".
    public var volume = "right"
    public var volumeBox: ChartBox?
    public var studyBoxes: [String: ChartBox] = [:]
    public var tradeBar: TradeBarPlace?
    /// The engine's studies, by key.
    public var studies: [String] = []
    public var settings = StudySettings()
    /// On the chart but not drawn: "ema20", "rsi", "volume", "script:<id>".
    public var hidden: Set<String> = []
    public var off: Set<ChartShown> = []
    public var style = ChartStyle.candles
    public var scale = ScaleMode.linear
    /// Another market laid over this one, or empty.
    public var compare = ""
    /// By market, without the broker's ending.
    public var drawings: [String: [ChartMarking]] = [:]
    public var views: [ChartView] = []
    /// The saved view that was opened last.
    public var viewId: String?
    /// Scripts on the chart, and ones taken off it, newest first.
    public var scripts: [ChartScript] = []
    public var shelf: [ChartScript] = []
    /// The timeframes kept at the top, in the member's order. Nil until they change them.
    public var favourites: [String]?
    public var frames: [String] { favourites ?? FavouriteFrames.usual }

    public init() {}

    static let mostScripts = 24, mostViews = 40
    public static let mostDrawings = 200

    public func drawn(on symbol: String) -> [ChartMarking] { drawings[ChartMarking.market(symbol)] ?? [] }
    /// Puts one in, or in place of the one with its name.
    public mutating func draw(_ d: ChartMarking, on symbol: String) {
        let key = ChartMarking.market(symbol)
        var list = drawings[key] ?? []
        if let i = list.firstIndex(where: { $0.id == d.id }) { list[i] = d } else { list.append(d) }
        drawings[key] = Array(list.suffix(LiveChart.mostDrawings))
    }
    public mutating func setDrawings(_ list: [ChartMarking], on symbol: String) { drawings[ChartMarking.market(symbol)] = list.isEmpty ? nil : list }
    static let indicators: [(key: String, kind: String)] = [
        ("ema20", "ema"), ("ema50", "ema"), ("ema200", "ema"), ("sma20", "sma"), ("bollinger", "bb"), ("vwap", "vwap"),
    ]
    private static let paneStudies = ["stoch": "stoch:14", "adx": "adx:14", "cvd": "cvd:1"]

    public func shows(_ what: ChartShown) -> Bool { !off.contains(what) }
    public func draws(_ key: String) -> Bool { !hidden.contains(key) }

    private static func tokens(_ value: Any?) -> [String]? {
        (value as? String)?.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }
    private static func texts(_ value: Any?) -> [String] { RawJSON.list(value).compactMap { $0 as? String } }
    private static func kind(_ token: String) -> String { String(token.split(separator: ":").first ?? "") }

    private func token(_ key: String, _ kind: String) -> String { "\(kind):\(key == "vwap" ? 1 : settings.whole(key))" }
    /// As the phone apps write them, with the length each is set to: ema:34.
    private var averages: [String] {
        var out: [String] = []
        for (key, kind) in LiveChart.indicators where overlays.contains(key) {
            let t = token(key, kind)
            if !out.contains(t) { out.append(t) }
        }
        return out
    }
    private var paneToken: String { pane.isEmpty ? "" : pane == "macd" ? "macd:14" : "\(pane):\(settings.whole(pane))" }

    // MARK: reading

    public static func read(_ w: [String: Any]) -> LiveChart {
        var c = LiveChart()
        c.settings = StudySettings.parse(w["chart_study_settings"])
        if let on = tokens(w["indicators"]) {
            for (key, kind) in indicators {
                if on.contains(c.token(key, kind)) { c.overlays.insert(key) } else { c.overlays.remove(key) }
            }
        }
        let rust = texts(w["rust_studies"])
        if rust.contains("supertrend") { c.overlays.insert("supertrend") }
        if let levels = RawJSON.bool(w["chart_levels"]) {
            if levels { c.overlays.insert("levels") } else { c.overlays.remove("levels") }
        }
        let panes = tokens(w["sub_charts"]) ?? []
        if let mine = panes.first(where: { ["rsi", "macd", "atr"].contains(kind($0)) }) {
            c.pane = kind(mine)
            // Another app may have given it another length.
            if c.pane != "macd", let n = mine.split(separator: ":").dropFirst().first.flatMap({ Int($0) }), (1...500).contains(n) {
                c.settings.values[c.pane] = n == 14 ? nil : ["period": .number(Double(n))]
            }
        }
        let own = rust.filter { StudySettings.isName($0) && $0 != "supertrend" && $0 != "tpo" }
        c.studies = Array(Set(own + panes.map(kind).filter { paneStudies[$0] != nil })).sorted()
        let dock = (w["volume_placement"] as? String)?.lowercased() ?? ""
        if ["right", "left", "bottom", "off"].contains(dock) { c.volume = dock }
        c.volumeBox = ChartBox.parse(w["chart_volume_box"])
        for (key, raw) in RawJSON.dict(w["chart_study_boxes"]) where StudySettings.isName(key) { c.studyBoxes[key] = ChartBox.parse(raw) }
        c.tradeBar = (w["chart_trade_bar"] as? String).flatMap(TradeBarPlace.init(rawValue:))
        c.hidden = Set(texts(w["chart_hidden"]))
        let show = RawJSON.dict(w["chart_show"])
        c.off = Set(ChartShown.allCases.filter { RawJSON.bool(show[$0.rawValue]) == false })
        // line_chart says line or candles; chart_style says which of each.
        let style = (w["chart_style"] as? String).flatMap(ChartStyle.init(rawValue:)) ?? .candles
        let line = RawJSON.bool(w["line_chart"]) ?? style.isLine
        c.style = line == style.isLine ? style : line ? .line : .candles
        c.scale = (w["chart_scale"] as? String).flatMap(ScaleMode.init(rawValue:)) ?? .linear
        c.compare = (w["chart_compare"] as? String) ?? ""
        for (market, list) in RawJSON.dict(w["drawings"]) {
            let mine = RawJSON.list(list).compactMap(ChartMarking.parse)
            if !mine.isEmpty { c.drawings[market] = mine }
        }
        c.views = RawJSON.list(w["views"]).compactMap(ChartView.parse)
        c.viewId = (w["activeViewId"] as? String).flatMap { id in c.views.contains { $0.id == id } ? id : nil }
        c.scripts = Array(RawJSON.list(w["pine_scripts"]).compactMap(ChartScript.parse).prefix(mostScripts))
        if w["favourite_timeframes"] is [Any] { c.favourites = texts(w["favourite_timeframes"]) }
        let on = Set(c.scripts.map(\.id))
        c.shelf = Array(RawJSON.list(w["pine_off"]).compactMap(ChartScript.parse).filter { !on.contains($0.id) }.prefix(mostScripts))
        return c
    }

    // MARK: writing

    /// `w` with the changes from `before` to this, and nothing else touched.
    public func write(over w: [String: Any], from before: LiveChart) -> [String: Any] {
        var next = w
        writeStudies(&next, w, before)
        writePlaces(&next, w, before)
        writeScripts(&next, w, before)
        if before.style != style { next["chart_style"] = style.rawValue; next["line_chart"] = style.isLine }
        if before.scale != scale { next["chart_scale"] = scale.rawValue }
        if before.compare != compare { next["chart_compare"] = compare }
        if before.favourites != favourites, let favourites { next["favourite_timeframes"] = favourites }
        writeDrawings(&next, w, before)
        if before.views != views {
            next["views"] = LiveChart.merged(w["views"], before.views, views, id: \.id, json: \.json, most: LiveChart.mostViews)
        }
        if before.viewId != viewId { next["activeViewId"] = viewId.map { $0 as Any } ?? NSNull() }
        return next
    }

    /// The list saved now with this device's changes: taken away, changed and added, by name.
    private static func merged<T: Equatable>(_ saved: Any?, _ was: [T], _ now: [T], id: (T) -> String, json: (T) -> [String: Any], most: Int) -> [Any] {
        let before = Dictionary(was.map { (id($0), $0) }, uniquingKeysWith: { $1 })
        let removed = Set(before.keys).subtracting(now.map(id))
        var changed: [String: T] = [:]
        for item in now where before[id(item)] != item { changed[id(item)] = item }
        var out: [Any] = []
        for item in RawJSON.list(saved) {
            // One this app cannot read is somebody else's: it stays.
            guard let o = item as? [String: Any], let name = o["id"] as? String else { out.append(item); continue }
            if removed.contains(name) { continue }
            // Fields another app keeps in it stay too.
            out.append(changed.removeValue(forKey: name).map { o.merging(json($0)) { $1 } } ?? o)
        }
        out += now.filter { changed[id($0)] != nil }.map(json)
        return Array(out.suffix(most))
    }

    private func writeDrawings(_ next: inout [String: Any], _ w: [String: Any], _ before: LiveChart) {
        guard before.drawings != drawings else { return }
        var all = RawJSON.dict(w["drawings"])
        for market in Set(before.drawings.keys).union(drawings.keys) where before.drawings[market] != drawings[market] {
            all[market] = LiveChart.merged(all[market], before.drawings[market] ?? [], drawings[market] ?? [], id: \.id, json: \.json, most: LiveChart.mostDrawings)
        }
        next["drawings"] = all
    }

    private func writeStudies(_ next: inout [String: Any], _ w: [String: Any], _ before: LiveChart) {
        let were = before.averages, are = averages
        if were != are {
            let list = (LiveChart.tokens(w["indicators"]) ?? were).filter { !were.contains($0) || are.contains($0) }
            next["indicators"] = (list + are.filter { !list.contains($0) }).joined(separator: ",")
        }
        if before.settings != settings {
            var all = RawJSON.dict(w["chart_study_settings"])
            for key in Set(before.settings.values.keys).union(settings.values.keys) where before.settings.values[key] != settings.values[key] {
                // A setting this app cannot read belongs to another app: it stays.
                var own = RawJSON.dict(all[key]).filter { SettingValue(json: $0.value) == nil }
                for (name, value) in settings.values[key] ?? [:] { own[name] = value.json }
                all[key] = own.isEmpty ? nil : own
            }
            next["chart_study_settings"] = all
        }
        if before.overlays.contains("levels") != overlays.contains("levels") { next["chart_levels"] = overlays.contains("levels") }
        var rust = LiveChart.texts(w["rust_studies"]), sub = LiveChart.tokens(w["sub_charts"]) ?? []
        let rustWas = rust, subWas = sub
        if before.overlays.contains("supertrend") != overlays.contains("supertrend") {
            rust.removeAll { $0 == "supertrend" }
            if overlays.contains("supertrend") { rust.append("supertrend") }
        }
        if before.paneToken != paneToken {
            sub.removeAll { LiveChart.kind($0) == before.pane || LiveChart.kind($0) == pane }
            // First, so it is the one every single-pane app shows.
            if !pane.isEmpty { sub.insert(paneToken, at: 0) }
        }
        for key in before.studies where !studies.contains(key) {
            rust.removeAll { $0 == key }
            sub.removeAll { LiveChart.kind($0) == key }
        }
        for key in studies where !before.studies.contains(key) {
            if let token = LiveChart.paneStudies[key] {
                if !sub.contains(where: { LiveChart.kind($0) == key }) { sub.append(token) }
            } else if !rust.contains(key) { rust.append(key) }
        }
        if rust != rustWas { next["rust_studies"] = rust }
        if sub != subWas { next["sub_charts"] = sub.joined(separator: ",") }
    }

    private func writePlaces(_ next: inout [String: Any], _ w: [String: Any], _ before: LiveChart) {
        if before.volume != volume { next["volume_placement"] = volume }
        if before.volumeBox != volumeBox { next["chart_volume_box"] = volumeBox.map { $0.json as Any } ?? NSNull() }
        if before.studyBoxes != studyBoxes {
            var boxes = RawJSON.dict(w["chart_study_boxes"])
            for key in Set(before.studyBoxes.keys).union(studyBoxes.keys) where before.studyBoxes[key] != studyBoxes[key] {
                boxes[key] = studyBoxes[key]?.json
            }
            next["chart_study_boxes"] = boxes
        }
        if before.tradeBar != tradeBar { next["chart_trade_bar"] = tradeBar.map { $0.rawValue as Any } ?? NSNull() }
        if before.hidden != hidden {
            let rest = LiveChart.texts(w["chart_hidden"]).filter { !before.hidden.contains($0) || hidden.contains($0) }
            next["chart_hidden"] = rest + hidden.subtracting(before.hidden).subtracting(rest).sorted()
        }
        if before.off != off {
            var show = RawJSON.dict(w["chart_show"])
            for what in before.off.symmetricDifference(off) { show[what.rawValue] = !off.contains(what) }
            next["chart_show"] = show
        }
    }

    private func writeScripts(_ next: inout [String: Any], _ w: [String: Any], _ before: LiveChart) {
        guard before.scripts != scripts || before.shelf != shelf else { return }
        /// The list saved now, with this device's changes: removed, changed and added.
        func merged(_ key: String, _ was: [ChartScript], _ now: [ChartScript], addedFirst: Bool) -> [[String: Any]] {
            let removed = Set(was.map(\.id)).subtracting(now.map(\.id))
            var changed: [String: ChartScript] = [:]
            for s in now where was.first(where: { $0.id == s.id }) != s { changed[s.id] = s }
            var out: [[String: Any]] = []
            for item in RawJSON.list(w[key]) {
                guard let o = item as? [String: Any], let id = o["id"] as? String, !removed.contains(id) else { continue }
                out.append(changed.removeValue(forKey: id)?.json ?? o)
            }
            let added = now.filter { changed[$0.id] != nil }.map(\.json)
            return addedFirst ? added + out : out + added
        }
        let on = Array(merged("pine_scripts", before.scripts, scripts, addedFirst: false).prefix(LiveChart.mostScripts))
        let ids = Set(on.compactMap { $0["id"] as? String })
        let aside = merged("pine_off", before.shelf, shelf, addedFirst: true).filter { !ids.contains($0["id"] as? String ?? "") }
        next["pine_scripts"] = on
        next["pine_off"] = Array(aside.prefix(LiveChart.mostScripts))
    }

    // MARK: changes a person makes

    public mutating func takeOff(script id: String) {
        guard let i = scripts.firstIndex(where: { $0.id == id }) else { return }
        shelf.insert(scripts.remove(at: i), at: 0)
        shelf = Array(shelf.prefix(LiveChart.mostScripts))
        hidden.remove("script:\(id)")
    }

    public mutating func putOn(_ script: ChartScript) {
        shelf.removeAll { $0.id == script.id }
        scripts.removeAll { $0.id == script.id }
        var on = script
        on.enabled = true
        scripts.append(on)
        scripts = Array(scripts.suffix(LiveChart.mostScripts))
    }

    public mutating func flip(_ what: ChartShown) {
        if off.contains(what) { off.remove(what) } else { off.insert(what) }
    }

    public var volumeShown: Bool { volume != "off" && !hidden.contains("volume") }
    /// On or off where it was: turning it on again keeps its place and size.
    public mutating func flipVolume() {
        if volumeShown { hidden.insert("volume"); return }
        hidden.remove("volume")
        if volume == "off" { volume = "right" }
    }

    /// Puts every place and switch back; studies, scripts, drawings and saved views stay.
    public mutating func backToStandard() {
        volumeBox = nil; studyBoxes = [:]; tradeBar = nil; off = []; hidden = []
        style = .candles; scale = .linear; compare = ""
    }
}

/// `/v1/me/chart-workspace`: one document every app shares.
public struct ChartWorkspace {
    public var version: Int64
    public var body: [String: Any]

    public init(version: Int64 = 0, body: [String: Any] = [:]) { self.version = version; self.body = body }

    public static func parse(_ data: Data) throws -> ChartWorkspace {
        let outer = RawJSON.dict(try RawJSON.object(data)["workspace"])
        guard let version = outer["version"] as? NSNumber else { throw ConnectionProblem("Your saved chart settings could not be read.") }
        return ChartWorkspace(version: version.int64Value, body: RawJSON.dict(outer["workspace"]))
    }

    public func put() throws -> Data {
        try RawJSON.data(["base_version": version, "workspace": body] as [String: Any])
    }

    /// Saves the difference from `before` to `after`. When another device saved
    /// first, its version is read and the same difference made to that, once.
    public static func save(from before: LiveChart, to after: LiveChart, over known: ChartWorkspace?,
                            get: () async throws -> Data, put: (Data) async throws -> Data) async throws -> ChartWorkspace {
        func attempt(_ base: ChartWorkspace) async throws -> ChartWorkspace {
            let next = ChartWorkspace(version: base.version, body: after.write(over: base.body, from: before))
            return try parse(try await put(try next.put()))
        }
        let base: ChartWorkspace
        if let known { base = known } else { base = try parse(try await get()) }
        do { return try await attempt(base) } catch let e as HubError where e.status == 409 {
            return try await attempt(try parse(try await get()))
        }
    }
}
