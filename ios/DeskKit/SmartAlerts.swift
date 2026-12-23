import Foundation

/// An alert on a drawing, watched by the engine of the connected MT5 account:
/// a sloped line, a zone or a level. It fires while that engine is running.
public struct SmartAlert: Identifiable {
    var raw: JSONDoc
    public var id: String { Doc.str(raw["id"]) }
    public var symbol: String { Doc.str(raw["symbol"]) }
    public var note: String { Doc.str(raw["note"]) }
    public var paused: Bool { Doc.isTrue(raw["paused"]) }
    public var once: Bool { !Doc.isFalse(raw["one_shot"]) }

    /// The one that watches this drawing.
    public static func id(drawing: String) -> String { "draw-\(drawing)" }

    public static func list(_ data: Data) throws -> [SmartAlert] {
        Doc.docs(try RawJSON.object(data)["alerts"]).filter { !Doc.str($0["id"]).isEmpty }.map { SmartAlert(raw: $0) }
    }

    /// Watching a drawing. Nil for one that has no price to cross.
    public init?(drawing d: ChartMarking, symbol: String, timeframe: String) {
        guard let kind = d.kind, let first = d.points.first else { return nil }
        let trigger: JSONDoc
        switch kind {
        case .trend_line, .ray:
            guard d.points.count >= 2 else { return nil }
            let last = d.points[1]
            trigger = ["kind": "trendline_cross", "t1": first.time, "p1": first.price, "t2": last.time, "p2": last.price,
                       "extend_right": kind == .ray, "direction": "either"] as [String: Any]
        case .rect:
            guard d.points.count >= 2 else { return nil }
            let words = (d.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            trigger = ["kind": "zone_touch", "lo": min(first.price, d.points[1].price), "hi": max(first.price, d.points[1].price),
                       "label": words.isEmpty ? "Zone" : words] as [String: Any]
        case .hline, .hray:
            trigger = ["kind": "price_cross", "level": first.price, "direction": "either"] as [String: Any]
        default: return nil
        }
        raw = ["id": SmartAlert.id(drawing: d.id), "symbol": symbol, "timeframe": timeframe, "trigger": trigger,
               "one_shot": true, "cooldown_ms": 0, "note": kind.label, "paused": false] as [String: Any]
    }

    init(raw: JSONDoc) { self.raw = raw }

    /// A trend line that is not extended cannot be crossed once its end has passed.
    public func over(now: Int64) -> Bool {
        let t = Doc.obj(raw["trigger"])
        guard Doc.str(t["kind"]) == "trendline_cross", Doc.isFalse(t["extend_right"]) else { return false }
        return Double(now) > max(Doc.num(t["t1"]), Doc.num(t["t2"]))
    }

    public func status(now: Int64) -> String {
        if over(now: now) { return "\u{2013} Over: the line has ended" }
        guard paused else { return "\u{25CF} Watching while the app is connected" }
        return once ? "\u{25CB} Off. Watch it again here, or set it again from the drawing." : "\u{25CB} Paused"
    }

    public func words(digits: Int) -> String {
        let t = Doc.obj(raw["trigger"]), market = marketName(symbol)
        func price(_ key: String) -> String { Format.price(Doc.num(t[key]), digits: digits) }
        let way = Doc.str(t["direction"]) == "up" ? " going up" : Doc.str(t["direction"]) == "down" ? " going down" : ""
        switch Doc.str(t["kind"]) {
        case "above": return "\(market) at or above \(price("level"))"
        case "below": return "\(market) at or below \(price("level"))"
        case "price_cross": return "\(market) crosses\(way) \(price("level"))"
        case "trendline_cross": return "\(market) crosses\(way) your \((note.isEmpty ? "line" : note).lowercased())"
        case "zone_touch": return "\(market) enters \(Doc.str(t["label"])), \(price("lo")) to \(price("hi"))"
        case "indicator_cross": return "\(market): a study crosses"
        default: return market
        }
    }

    public func body(paused: Bool? = nil) throws -> Data {
        guard let paused else { return try RawJSON.data(raw) }
        return try RawJSON.data(Doc.with(raw, "paused", paused))
    }

    /// The engine's own event when one fires.
    public struct Fired {
        public var id: String, symbol: String, price: Double, at: Int64
        public static func parse(_ data: Data) -> Fired? {
            guard let o = try? RawJSON.object(data) else { return nil }
            let id = Doc.str(o["id"])
            guard !id.isEmpty else { return nil }
            return Fired(id: id, symbol: Doc.str(o["symbol"]), price: Doc.num(o["price"]), at: Int64(Doc.num(o["triggered_ms"])))
        }
    }
}

extension DeskClient {
    public func smartAlerts() async throws -> [SmartAlert] { try SmartAlert.list(try await call(request("/smart-alerts"))) }
    public func saveSmartAlert(_ alert: SmartAlert, paused: Bool? = nil) async throws {
        _ = try await call(request("/smart-alerts", method: "POST", body: try alert.body(paused: paused)))
    }
    public func deleteSmartAlert(_ id: String) async throws {
        let name = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) ?? id
        _ = try await call(request("/smart-alerts/\(name)", method: "DELETE"))
    }
}
