import Foundation

/// A script in the marketplace, as the brand lists it.
public struct MarketScript: Identifiable, Equatable {
    public var id: Int64
    public var name: String
    public var description: String
    /// Who made it and how it is liked, in words.
    public var about: String
    /// What its checked backtest showed; nil when nobody checked one.
    public var verified: String?
    public var installed: Bool
    public var mine: Bool
    public var entitled: Bool
    public var trialDays: Int
    /// Whether this person may read its code.
    public var readable: Bool
    /// 1 to 5, or 0 when not rated.
    public var myRating: Int

    public static func list(_ data: Data) throws -> [MarketScript] {
        RawJSON.list(try RawJSON.object(data)["scripts"]).compactMap { item in
            let o = RawJSON.dict(item)
            guard let id = (o["id"] as? NSNumber)?.int64Value, id > 0 else { return nil }
            let owner = RawJSON.text(RawJSON.dict(o["owner"])["name"]) ?? "", stars = RawJSON.number(o["avg_rating"]) ?? 0
            let installs = Int(RawJSON.number(o["install_count"]) ?? 0), language = (RawJSON.text(o["language"]) ?? "pine").capitalized
            let parts = [owner.isEmpty ? "" : "By \(owner)", "\(language) \(RawJSON.text(o["kind"]) ?? "indicator")",
                         stars > 0 ? "\u{2605} \(Format.number(stars, digits: 1)) of 5" : "Not rated yet", "\(installs) install\(installs == 1 ? "" : "s")"]
            return MarketScript(id: id, name: RawJSON.text(o["name"]) ?? "Script", description: RawJSON.text(o["description"]) ?? "",
                                about: parts.filter { !$0.isEmpty }.joined(separator: ", "), verified: checked(o["verified_backtest"]),
                                installed: RawJSON.bool(o["installed"]) ?? false, mine: RawJSON.bool(o["mine"]) ?? false,
                                entitled: RawJSON.bool(o["entitled"]) ?? true, trialDays: Int(RawJSON.number(o["trial_days"]) ?? 0),
                                readable: RawJSON.bool(o["can_read_source"]) ?? false, myRating: Int(RawJSON.number(o["my_rating"]) ?? 0))
        }
    }

    private static func checked(_ value: Any?) -> String? {
        guard let b = value as? [String: Any] else { return nil }
        let steady = RawJSON.bool(b["non_repainting"]) == true ? "does not change past signals" : "can change past signals"
        return "\u{2713} Verified: won \(Format.number(RawJSON.number(b["profit_factor"]) ?? 0)) per 1 lost, fell \(Format.number(RawJSON.number(b["max_drawdown_pct"]) ?? 0, digits: 1))% at most, \(steady)"
    }
}
