import Foundation

// The trade copier's rules (`/copier/rules`, `/copier/preview`; crates/talyon-copier).
// The engine keeps the rules and works out what each account would get. It
// does not place those trades, and the page says so.

public enum CopySize: String, CaseIterable, Equatable {
    case risk = "risk_pct_match", equity = "equity_ratio", times = "lot_multiplier", fixed = "fixed_lot"

    public var label: String {
        switch self {
        case .risk: return "Same % risk"
        case .equity: return "By account size"
        case .times: return "Times the lots"
        case .fixed: return "Fixed lots"
        }
    }
    public var words: String {
        switch self {
        case .risk: return "Risks the same share of its own money. A trade without a stop has no known risk, so it gets the same lots."
        case .equity: return "Twice the money, twice the lots."
        case .times: return "The lots of the first trade, multiplied by this."
        case .fixed: return "The same lots every time."
        }
    }
    public var takesNumber: Bool { self == .times || self == .fixed }
    public var usual: Double { self == .fixed ? 0.01 : 1 }
}

public struct CopyRule: Equatable, Identifiable {
    public var id = UUID()
    public var account: String
    public var on: Bool
    public var size: CopySize
    public var amount: Double
    public var invert, copyStops: Bool
    public var slippage: Double
    /// This market's name at the other broker.
    public var names: [String: String]
    /// Everything as it came, so a rule set elsewhere keeps what is not shown here.
    private var raw: JSONDoc = [:]

    public init(account: String) {
        self.account = account; on = true; size = .risk; amount = 1; invert = false; copyStops = true; slippage = 15; names = [:]
    }

    init(_ d: JSONDoc) {
        raw = d
        account = Doc.str(d["account_id"]); on = Doc.isTrue(d["enabled"])
        let mode = Doc.obj(d["scale_mode"])
        size = CopySize(rawValue: Doc.str(mode["mode"])) ?? .risk
        amount = Doc.num(mode["value"], size.usual)
        invert = Doc.isTrue(d["invert"]); copyStops = !Doc.isFalse(d["copy_sl_tp"]); slippage = Doc.num(d["max_slippage_pips"], 15)
        names = Doc.obj(d["symbol_overrides"]).compactMapValues { $0 as? String }
    }

    public static func == (a: CopyRule, b: CopyRule) -> Bool { a.id == b.id && RawJSON.same(a.json, b.json) }

    public var json: JSONDoc {
        var d = raw
        d["account_id"] = account.trimmingCharacters(in: .whitespaces)
        d["enabled"] = on
        d["scale_mode"] = size.takesNumber ? ["mode": size.rawValue, "value": RawJSON.wire(amount)] as JSONDoc : ["mode": size.rawValue] as JSONDoc
        d["invert"] = invert
        d["copy_sl_tp"] = copyStops
        d["max_slippage_pips"] = RawJSON.wire(slippage)
        d["symbol_overrides"] = names
        return d
    }
    public var summary: String {
        let sized = size.takesNumber ? "\(size.label.lowercased()): \(Format.volume(amount))" : size.label.lowercased()
        return "\(sized)\(invert ? ", the other way round" : "")\(copyStops ? "" : ", without stops or targets")"
    }

    public static func parse(_ data: Data) throws -> [CopyRule] { Doc.docs(try RawJSON.object(data)["rules"]).map { CopyRule($0) } }

    /// Why these cannot be saved; nil when they can.
    public static func problem(_ rules: [CopyRule]) -> String? {
        var seen = Set<String>()
        for r in rules {
            let name = r.account.trimmingCharacters(in: .whitespaces)
            if name.isEmpty { return "Give every account its login or name." }
            if !seen.insert(name.lowercased()).inserted { return "\(name) is in the list twice." }
            if r.size.takesNumber, !(r.amount > 0) { return "Set an amount above zero for \(name)." }
            if !(r.slippage >= 0) { return "The furthest price for \(name) cannot be below zero." }
        }
        return nil
    }
}

/// What one account would get for a trade.
public struct CopyPlan: Equatable, Identifiable {
    public var account, words: String
    public var ok: Bool
    public var id: String { account }

    static func parse(_ data: Data) throws -> [CopyPlan] {
        Doc.docs(try RawJSON.object(data)["plans"]).map { d in
            let account = Doc.str(d["account_id"])
            guard Doc.isTrue(d["ok"]) else {
                let why = Doc.str(d["reason"])
                return CopyPlan(account: account, words: why == "follower disabled" ? "Switched off" : HubWords.sentence(why.isEmpty ? "it would not be copied" : why), ok: false)
            }
            let p = Doc.obj(d["plan"])
            var words = "\(Format.directionTag(Doc.str(p["side"]))) \(Format.volume(Doc.num(p["volume"]))) lots of \(Doc.str(p["symbol"]))"
            let sl = Doc.num(p["sl"]), tp = Doc.num(p["tp"])
            if sl > 0 { words += ", stop \(Format.volume(sl))" }
            if tp > 0 { words += ", target \(Format.volume(tp))" }
            return CopyPlan(account: account, words: words, ok: true)
        }
    }

    /// The trade being copied, with what it risks when it has a stop that can lose.
    static func master(_ p: CorePosition, spec: CoreSpec?, equity: Double) -> JSONDoc {
        var risk = 0.0
        let losing = p.isBuy ? p.priceOpen - p.sl : p.sl - p.priceOpen
        if p.sl > 0, losing > 0, let spec, spec.tickSize > 0 { risk = losing / spec.tickSize * spec.tickValue * p.volume }
        return ["symbol": p.symbol, "side": p.isBuy ? "buy" : "sell", "volume": p.volume, "entry_price": p.priceOpen, "sl": p.sl, "tp": p.tp,
                "master_equity": equity, "master_risk_cash": risk] as JSONDoc
    }
}

extension DeskClient {
    public func copyRules() async throws -> [CopyRule] { try CopyRule.parse(try await call(request("/copier/rules"))) }
    public func saveCopyRules(_ rules: [CopyRule]) async throws {
        _ = try await call(request("/copier/rules", method: "PUT", body: try RawJSON.data(["rules": rules.map(\.json)] as JSONDoc)))
    }
    /// What the saved rules would do with this trade. Nothing is placed.
    public func copyPreview(_ p: CorePosition, spec: CoreSpec?, equity: Double, followerEquity: Double?) async throws -> [CopyPlan] {
        var body: JSONDoc = ["master": CopyPlan.master(p, spec: spec, equity: equity)]
        if let followerEquity, followerEquity > 0 { body["follower_equity"] = followerEquity }
        return try CopyPlan.parse(try await call(request("/copier/preview", method: "POST", body: try RawJSON.data(body))))
    }
}
