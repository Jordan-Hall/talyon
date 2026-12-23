import Foundation

// The strategy builder without its screens: words, defaults, the engine's
// limits and the edits, the same as the web's trading/strategy-builder.ts.
// Every edit starts from the saved document, so a field this app does not know
// survives, and an optional field is left out exactly when the engine leaves
// it out.

public enum RunMode: String, CaseIterable {
    case auto, alert, off
    public var label: String {
        switch self {
        case .auto: return "Auto"
        case .alert: return "Alert"
        case .off: return "Off"
        }
    }
    public var sentence: String {
        switch self {
        case .auto: return "Places the trade by itself when the setup appears."
        case .alert: return "Tells you when the setup appears, with one tap to place it; places nothing by itself."
        case .off: return "Not watched."
        }
    }
}

public enum StrategyBuilder {
    public static let steps = ["Markets and timeframe", "Entry triggers", "Confirmations", "Stop and target", "Exits", "Session and risk", "Review"]
    public static let timeframes = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"]
    static let seconds: [String: Double] = ["M1": 60, "M5": 300, "M15": 900, "M30": 1800, "H1": 3600, "H4": 14400, "D1": 86400]
    public static let maxAlso = 4
    public static let maxWithinBars = 50
    public static let maxConfirmations = 10

    // MARK: - markets

    static let fxMajors = ["EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD"]
    static let indexMarkets = ["SP500", "NAS100", "GER40"]
    /// Offered besides the account's own watched markets.
    static let usualMarkets = fxMajors + indexMarkets + ["BTCUSD", "ETHUSD", "XAUUSD"]

    /// Every name once, in the order first seen.
    static func once(_ names: [String]) -> [String] {
        var seen = Set<String>()
        return names.filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty && seen.insert($0).inserted }
    }
    public static func symbols(_ strategy: JSONDoc) -> [String] { Doc.words(strategy["symbols"]) }
    public static func markets(watched: [String], _ strategy: JSONDoc) -> [String] { once(watched + usualMarkets + symbols(strategy)) }

    private static let indexNames = [("SP500", "SP500"), ("US500", "SP500"), ("NAS100", "NAS100"), ("US100", "NAS100"),
                                     ("USTEC", "NAS100"), ("GER40", "GER40"), ("GER30", "GER40")]
    /// SP500, NAS100 or GER40 for any of their broker names; nil for the rest.
    static func indexSymbol(_ symbol: String) -> String? {
        let s = symbol.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        return indexNames.first { s.hasPrefix($0.0) }?.1
    }
    static func allIndices(_ symbols: [String]) -> Bool { !symbols.isEmpty && symbols.allSatisfy { indexSymbol($0) != nil } }

    /// Crypto trades at the weekend; the rest does not.
    public static func tradesWeekends(_ symbol: String) -> Bool {
        let s = symbol.uppercased()
        return ["BTC", "ETH", "LTC", "XRP", "SOL", "ADA", "DOGE", "BNB", "DOT", "BCH", "LINK", "AVAX", "CRYPTO", "BITCOIN"].contains { s.hasPrefix($0) }
    }

    // MARK: - entry triggers

    static let entryKinds: [(kind: String, label: String, mainOnly: Bool)] = [
        ("structure_break", "Structure break", false), ("level_bounce", "Bounce off a level", false),
        ("trend_line_break", "Trend line break", false), ("research", "Chart setup", false), ("vwap", "VWAP", false),
        ("order_block", "Order block retest", false), ("ma_cross", "Moving averages cross", false),
        ("smt", "SMT divergence (FX and gold)", false), ("double_pattern", "M and W (double top or bottom)", true),
        ("deterministic", "Fixed model", true),
    ]
    /// Held up on no market and timeframe tested: shown only to a strategy already using one.
    private static let notOffered = ["deterministic", "liquidity_sweep", "pullback"]
    static func offered(_ choices: [(String, String)], _ current: String) -> [(String, String)] {
        choices.filter { $0.0 == current || !notOffered.contains($0.0) }
    }
    static let smtPeers = [("USDJPY", "USD/JPY"), ("GBPUSD", "GBP/USD"), ("USDCAD", "USD/CAD"), ("GBPJPY", "GBP/JPY"), ("DXY", "US Dollar Index (DXY)")]
    static let vwapAnchors = [("day", "Daily VWAP"), ("week", "Weekly VWAP")]
    static let mwWays = [("second_top", "At the second top"), ("break", "On the break of the middle line"), ("retest", "On the retest of the middle line")]
    static let vwapModes = [("pullback", "Pullback to VWAP, with the trend"), ("fade", "Fade a band, back to VWAP")]
    static let structureKinds = [("bos", "Break of structure (BOS)"), ("choch", "Change of character (CHoCH)"), ("mss", "Market structure shift (MSS)")]
    static let researchSetups = [
        ("trend_pullback", "Pullback in a trend"), ("donchian_breakout", "Breakout of the recent range"), ("range_reversion", "Back into the range"),
        ("liquidity_sweep", "Liquidity sweep"), ("session_retest", "Session high or low retest"), ("fvg_retest", "Fair value gap retest"),
        ("ifvg_retest", "Inverse fair value gap retest"), ("rsi_pullback", "Sharp dip in a trend"), ("bollinger_squeeze", "Squeeze breakout"),
        ("inside_bar_breakout", "Inside bar breakout"), ("session_breakout", "Opening range breakout"),
        ("turn_of_month", "Turn of the month (daily indices)"), ("ibs_reversion", "Close near the low (daily indices)"),
    ]
    static let dailyIndexSetups = ["turn_of_month", "ibs_reversion"]
    static let maTypes = [("sma", "Simple"), ("ema", "Exponential")]

    static func setupChoices(_ timeframe: String, _ symbols: [String], _ current: String) -> [(String, String)] {
        let daily = timeframe == "D1" && allIndices(symbols)
        return offered(researchSetups, current).filter { $0.0 == current || daily || !dailyIndexSetups.contains($0.0) }
    }

    struct SetupField {
        var key: String, label: String
        var min: Double, max: Double
        var whole = true
        /// The engine's own value when none is given.
        var engine: Double
        var omitAtDefault = false
        /// "RSI length (candles)" → "RSI length".
        var short: String { label.components(separatedBy: " (").first ?? label }
    }
    static let setupFields: [String: [SetupField]] = [
        "rsi_pullback": [
            SetupField(key: "slow", label: "Trend average (candles)", min: 13, max: 250, engine: 48),
            SetupField(key: "rsi_period", label: "RSI length (candles)", min: 2, max: 50, engine: 2, omitAtDefault: true),
            SetupField(key: "rsi_level", label: "Buy when RSI is under (sells over 100 minus this)", min: 1, max: 49, engine: 10, omitAtDefault: true),
        ],
        "bollinger_squeeze": [
            SetupField(key: "lookback", label: "Band length (candles)", min: 3, max: 200, engine: 20),
            SetupField(key: "band_sd", label: "Band width (deviations)", min: 0.5, max: 4, whole: false, engine: 2, omitAtDefault: true),
            SetupField(key: "squeeze_bars", label: "Narrowest of the last (candles)", min: 10, max: 250, engine: 120, omitAtDefault: true),
        ],
        "inside_bar_breakout": [
            SetupField(key: "fast", label: "Fast average (candles)", min: 2, max: 100, engine: 12),
            SetupField(key: "slow", label: "Slow average (candles)", min: 3, max: 250, engine: 48),
        ],
        "session_breakout": [SetupField(key: "session_range_minutes", label: "Range length (minutes)", min: 5, max: 240, engine: 60)],
        "turn_of_month": [SetupField(key: "slow", label: "Buy only above the average of (days)", min: 13, max: 250, engine: 48)],
        "ibs_reversion": [SetupField(key: "slow", label: "Buy only above the average of (days)", min: 13, max: 250, engine: 48)],
    ]
    private static func setupDefaults(_ setup: String) -> JSONDoc {
        switch setup {
        case "rsi_pullback": return ["slow": 200]
        case "bollinger_squeeze": return ["lookback": 20]
        case "inside_bar_breakout": return ["fast": 20, "slow": 50]
        case "session_breakout": return ["session_start_utc": 480, "session_range_minutes": 60, "session_zone": "london"]
        case "turn_of_month", "ibs_reversion": return ["slow": 200, "long_only": true]
        default: return [:]
        }
    }
    /// The clocks an opening range may follow; UTC is the engine's own and left out.
    static let sessionZones = [("fixed", "UTC"), ("london", "London"), ("new_york", "New York")]
    static let openMinutes = [("0", ":00"), ("15", ":15"), ("30", ":30"), ("45", ":45")]
    static let squeezeCandles = 298.0

    static func setup(_ entry: JSONDoc) -> String {
        let s = Doc.str(Doc.obj(entry["model"])["setup"])
        return s.isEmpty ? "trend_pullback" : s
    }
    /// A named system starts from its library settings; picking the current one changes nothing.
    public static func chooseSetup(_ entry: JSONDoc, _ name: String) -> JSONDoc {
        if setup(entry) == name { return entry }
        return Doc.with(entry, "model", setupDefaults(name).merging(["setup": name]) { _, new in new })
    }
    static func setModel(_ entry: JSONDoc, _ key: String, _ value: Any) -> JSONDoc {
        let model = Doc.obj(entry["model"])
        let field = setupFields[Doc.str(model["setup"])]?.first { $0.key == key }
        let omit = (field?.omitAtDefault == true && RawJSON.number(value) == field?.engine) || (key == "session_zone" && value as? String == "fixed")
        return Doc.with(entry, "model", omit ? Doc.without(model, key) : Doc.with(model, key, value))
    }
    static func openMinute(_ model: JSONDoc) -> Double { Doc.num(model["session_start_utc"], 420) }

    /// Why the engine would refuse a named system's settings, or why an opening range would never fire.
    static func setupProblem(_ modelValue: Any?, _ timeframe: String, _ symbols: [String]) -> String? {
        let model = Doc.obj(modelValue)
        let setup = Doc.str(model["setup"])
        if dailyIndexSetups.contains(setup) {
            if timeframe != "D1" { return "This setup runs on daily (D1) candles only." }
            if !Doc.isTrue(model["long_only"]) { return "This setup buys only." }
            if !allIndices(symbols) { return "This setup trades the index markets only (SP500, NAS100, GER40)." }
        }
        guard let fields = setupFields[setup] else { return nil }
        func v(_ key: String) -> Double { Doc.num(model[key], fields.first { $0.key == key }?.engine ?? 0) }
        for f in fields {
            let n = v(f.key)
            if !(n >= f.min && n <= f.max) || (f.whole && !Doc.whole(n)) { return "\(f.short): \(Doc.plain(f.min)) to \(Doc.plain(f.max))." }
        }
        if setup == "inside_bar_breakout", v("slow") <= v("fast") { return "The slow average needs more candles than the fast one." }
        if setup == "bollinger_squeeze", v("lookback") + v("squeeze_bars") > squeezeCandles {
            return "Band length plus \u{201C}Narrowest of the last\u{201D}: at most \(Doc.plain(squeezeCandles)) candles together."
        }
        if setup == "session_breakout" {
            let start = openMinute(model), range = v("session_range_minutes")
            if !Doc.whole(start) || start < 0 || start >= 1440 { return "The range opens between 00:00 and 23:59." }
            if let zone = model["session_zone"], !sessionZones.contains(where: { $0.0 == zone as? String }) { return "Choose UTC, London or New York for the clock." }
            if range > 1440 - start { return "The range must end by midnight." }
            let candle = (seconds[timeframe] ?? 0) / 60
            if !(candle > 0 && candle <= 60) { return "An opening range needs candles of an hour or shorter (M1 to H1)." }
            if range.truncatingRemainder(dividingBy: candle) != 0 { return "Range length: a whole number of \(timeframe) candles (\(Doc.plain(candle)) minutes each)." }
            if start.truncatingRemainder(dividingBy: candle) != 0 { return "The range must start where a \(timeframe) candle starts." }
        }
        return nil
    }

    /// A fresh trigger of this kind, with the engine's defaults.
    public static func defaultEntry(_ kind: String) -> JSONDoc {
        switch kind {
        case "level_bounce": return ["kind": kind, "min_touches": 2]
        case "trend_line_break": return ["kind": kind, "min_score": 0.5]
        case "research": return ["kind": kind, "model": ["setup": "trend_pullback"]]
        case "deterministic": return ["kind": kind]
        case "vwap": return ["kind": kind, "anchor": "day", "band": 2, "mode": "fade"]
        case "order_block": return ["kind": kind, "pivot": 2, "max_age": 120, "fresh": true]
        case "ma_cross": return ["kind": kind, "fast": 9, "fast_ma": "ema", "slow": 21, "slow_ma": "ema", "buy": true, "sell": true]
        case "smt": return ["kind": kind, "peer": "USDJPY", "inverted": true, "lookback": 20, "require_full_engulfing": true, "two_swing_stop": true, "require_htf_irl": true]
        case "double_pattern": return ["kind": kind, "way": "break", "tolerance_atr": 0.3, "depth_atr": 1, "lookback": 60, "pivot": 3]
        default: return ["kind": "structure_break", "kinds": ["bos", "choch"]]
        }
    }

    public static func entryLabel(_ entry: JSONDoc) -> String {
        let kind = Doc.str(entry["kind"])
        func p(_ key: String, _ fallback: Double) -> String { Doc.plain(Doc.num(entry[key], fallback)) }
        switch kind {
        case "structure_break":
            let kinds = Doc.words(entry["kinds"]).map { $0.lowercased() == "choch" ? "CHoCH" : $0.uppercased() }
            return "Structure break (\(kinds.isEmpty ? "any" : kinds.joined(separator: " or ")))"
        case "level_bounce": return "Bounce off a level touched \(p("min_touches", 2)) times or more"
        case "trend_line_break": return "Trend line break (score \(p("min_score", 0.5)) or more)"
        case "research":
            let s = setup(entry)
            return "Chart setup: \(researchSetups.first { $0.0 == s }?.1 ?? s)"
        case "deterministic": return "Fixed model"
        case "h1_breakout": return "Hourly breakout"
        case "vwap":
            let anchor = Doc.str(entry["anchor"]) == "week" ? "weekly" : "daily", band = Doc.num(entry["band"])
            if Doc.str(entry["mode"]) == "fade" { return "VWAP fade from the \(Doc.plain(band)) deviation band (\(anchor)), back to VWAP" }
            return "Pullback to \(band > 0 ? "the \(Doc.plain(band)) deviation band" : "VWAP") (\(anchor)), with the trend"
        case "order_block":
            return "Order block retest (blocks up to \(p("max_age", 120)) candles old\(Doc.isFalse(entry["fresh"]) ? "" : ", first return only"))"
        case "double_pattern":
            return "M and W, \((mwWays.first { $0.0 == Doc.str(entry["way"]) }?.1 ?? "On the break of the middle line").lowercased())"
        case "ma_cross":
            func ma(_ key: String) -> String { Doc.str(entry[key]) == "sma" ? "simple" : "exponential" }
            let sides = Doc.isFalse(entry["buy"]) ? "sells only" : Doc.isFalse(entry["sell"]) ? "buys only" : "buys and sells"
            return "Moving averages cross: \(ma("fast_ma")) \(p("fast", 9)) over \(ma("slow_ma")) \(p("slow", 21)), \(sides)"
        case "failed_break": return "Failed break of a previous high or low"
        case "level_cluster": return "Level cluster reversal"
        case "smt":
            let peer = Doc.str(entry["peer"])
            return "SMT divergence vs \(Doc.isTrue(entry["inverted"]) ? "inverse " : "")\(peer.isEmpty ? "USDJPY" : peer) (\(p("lookback", 20)) bars)"
        case "pine": return "Custom Pine Script strategy"
        default: return kind.isEmpty ? "No trigger" : kind
        }
    }

    static func maCrossProblem(_ e: JSONDoc) -> String? {
        let fast = Doc.num(e["fast"], 9), slow = Doc.num(e["slow"], 21)
        if ![fast, slow].allSatisfy({ Doc.whole($0) && $0 >= 1 && $0 <= 500 }) { return "Each moving average is 1 to 500 candles." }
        if slow <= fast { return "The slow average needs more candles than the fast one." }
        if Doc.isFalse(e["buy"]) && Doc.isFalse(e["sell"]) { return "Take buys, sells or both on the moving averages cross." }
        return nil
    }

    public static func triggers(_ strategy: JSONDoc) -> [JSONDoc] { [Doc.obj(strategy["entry"])] + Doc.docs(strategy["also"]) }

    /// Replaces trigger `index`; 0 is the main one.
    public static func setTrigger(_ strategy: JSONDoc, _ index: Int, _ entry: JSONDoc) -> JSONDoc {
        if index == 0 { return Doc.with(strategy, "entry", entry) }
        return withAlso(strategy, Doc.docs(strategy["also"]).enumerated().map { $0.offset == index - 1 ? entry : $0.element })
    }
    public static func addTrigger(_ strategy: JSONDoc) -> JSONDoc {
        let also = Doc.docs(strategy["also"])
        return also.count >= maxAlso ? strategy : withAlso(strategy, also + [defaultEntry("structure_break")])
    }
    public static func removeTrigger(_ strategy: JSONDoc, _ index: Int) -> JSONDoc {
        if index == 0 { return strategy }
        return withAlso(strategy, Doc.docs(strategy["also"]).enumerated().filter { $0.offset != index - 1 }.map(\.element))
    }
    /// `also`, left out when empty, and with it the way they combine.
    private static func withAlso(_ strategy: JSONDoc, _ also: [JSONDoc]) -> JSONDoc {
        also.isEmpty ? Doc.without(strategy, "also", "combine", "within_bars") : Doc.with(strategy, "also", also)
    }
    static func anyTrigger(_ strategy: JSONDoc) -> Bool { Doc.str(strategy["combine"]) == "any" }
    static func setCombine(_ strategy: JSONDoc, any: Bool) -> JSONDoc {
        any ? Doc.with(strategy, "combine", "any") : Doc.without(strategy, "combine")
    }
    static func setWithinBars(_ strategy: JSONDoc, _ bars: Any) -> JSONDoc {
        RawJSON.number(bars) == 0 ? Doc.without(strategy, "within_bars") : Doc.with(strategy, "within_bars", bars)
    }

    // MARK: - confirmations

    static let confirmationKinds = [
        ("ema_trend", "Trend agrees"), ("rsi", "Momentum agrees"), ("atr_band", "Market moving enough"), ("htf_bias", "Bigger picture agrees"),
        ("near_level", "Near a zone"), ("away_from_level", "Room to run"), ("away_from_opposing_fvg", "Clear of opposing FVG"),
        ("candle", "Candle pattern"), ("vwap_side", "Right side of VWAP"), ("flow", "Order flow agrees"), ("volume", "Volume spike"),
        ("in_order_block", "In an order block"), ("rsi_divergence", "RSI divergence"), ("when_near", "Confirm when near zone"),
        ("any_of", "Any of these (OR group)"),
    ]
    static let levelKinds = [("period_levels", "day/week/month level"), ("fvg", "fair value gap (FVG)"), ("sr_levels", "support or resistance zone"),
                             ("session", "session high or low")]
    static let candlePatterns = [("engulfing", "engulfing"), ("full_engulfing", "full engulfing (body + wick)"), ("pin_bar", "pin bar"),
                                 ("inside_bar_break", "inside bar break"), ("strong_close", "strong close")]
    static func capitalised(_ list: [(String, String)]) -> [(String, String)] { list.map { ($0.0, $0.1.prefix(1).uppercased() + $0.1.dropFirst()) } }

    static func higherTimeframe(_ timeframe: String) -> String {
        guard let i = timeframes.firstIndex(of: timeframe) else { return "H4" }
        return timeframes[min(i + 2, timeframes.count - 1)]
    }

    public static func defaultConfirmation(_ kind: String, _ timeframe: String) -> JSONDoc {
        switch kind {
        case "rsi": return ["kind": kind, "period": 14, "min": 50, "max": 80, "mirror": true]
        case "atr_band": return ["kind": kind, "period": 14, "min_pips": 10, "max_pips": 0]
        case "htf_bias": return ["kind": kind, "timeframe": higherTimeframe(timeframe)]
        case "near_level": return ["kind": kind, "levels": "period_levels", "max_atr": 0.5]
        case "away_from_level": return ["kind": kind, "max_atr": 1]
        case "away_from_opposing_fvg": return ["kind": kind, "max_atr": 1.5, "timeframe": higherTimeframe(timeframe)]
        case "candle": return ["kind": kind, "pattern": "engulfing"]
        case "vwap_side": return ["kind": kind, "anchor": "day"]
        case "flow": return ["kind": kind, "bars": 3]
        case "volume": return ["kind": kind, "lookback": 20, "min": 1.5]
        case "in_order_block": return ["kind": kind, "pivot": 2, "max_age": 120]
        case "rsi_divergence": return ["kind": kind, "period": 14, "lookback": 40, "recent": 10]
        case "when_near": return ["kind": kind, "zones": ["period_levels", "fvg"], "max_atr": 0.75, "require": ["kind": "candle", "pattern": "strong_close"]]
        case "any_of": return ["kind": kind, "min_pass": 1, "checks": [["kind": "candle", "pattern": "strong_close"], ["kind": "candle", "pattern": "engulfing"]]]
        default: return ["kind": "ema_trend", "fast": 20, "slow": 50, "timeframe": ""]
        }
    }

    public static func confirmationLabel(_ c: JSONDoc, _ timeframe: String) -> String {
        func p(_ key: String, _ fallback: Double = 0) -> String { Doc.plain(Doc.num(c[key], fallback)) }
        let tf = Doc.str(c["timeframe"])
        switch Doc.str(c["kind"]) {
        case "ema_trend": return "Trend agrees (EMA \(p("fast")) over \(p("slow")) on \(tf.isEmpty ? timeframe : tf))"
        case "rsi": return "Momentum agrees (RSI \(p("period", 14)) between \(p("min")) and \(p("max"))\(Doc.isFalse(c["mirror"]) ? "" : ", mirrored for sells"))"
        case "atr_band":
            let low = Doc.num(c["min_pips"]), high = Doc.num(c["max_pips"]), period = p("period", 14)
            if high > 0 && low > 0 { return "Market moving enough (ATR \(period) between \(Doc.plain(low)) and \(Doc.plain(high)) pips)" }
            if high > 0 { return "Market calm enough (ATR \(period) at most \(Doc.plain(high)) pips)" }
            if low > 0 { return "Market moving enough (ATR \(period) at least \(Doc.plain(low)) pips)" }
            return "Market moving (ATR \(period), no limits set)"
        case "htf_bias": return "Bigger picture agrees (\(tf.isEmpty ? "no timeframe" : tf) bias)"
        case "near_level": return "Near a level (a \(levelKinds.first { $0.0 == Doc.str(c["levels"]) }?.1 ?? "level") within \(p("max_atr")) ATR)"
        case "away_from_level": return "Room to run (no day/week/month level within \(p("max_atr")) ATR ahead)"
        case "away_from_opposing_fvg": return "Clear of opposing FVG (no unmitigated opposing FVG within \(p("max_atr", 1.5)) ATR\(tf.isEmpty ? "" : " incl. \(tf)"))"
        case "candle":
            let pattern = Doc.str(c["pattern"])
            return "Candle pattern (\(candlePatterns.first { $0.0 == pattern }?.1 ?? pattern))"
        case "vwap_side": return "Right side of VWAP (\(Doc.str(c["anchor"]) == "week" ? "weekly" : "daily"))"
        case "flow": return "Order flow agrees (last \(p("bars", 3)) candles of live Bitcoin order flow)"
        case "volume": return "Volume spike (\(p("min", 1.5))\u{00D7} the \(p("lookback", 20))-candle average)"
        case "in_order_block": return "In an order block (up to \(p("max_age", 120)) candles old)"
        case "rsi_divergence": return "RSI divergence (RSI \(p("period", 14)), last \(p("recent", 10)) candles against the \(p("lookback", 40)) before)"
        case "when_near":
            let zones = c["zones"] is [Any] ? Doc.words(c["zones"]).map { z in levelKinds.first { $0.0 == z }?.1 ?? z }.joined(separator: " / ") : "zone"
            return "Confirm when near \(zones) (\(p("max_atr", 0.75)) ATR \u{2192} \(confirmationLabel(Doc.obj(c["require"]), timeframe)))"
        case "any_of":
            let checks = Doc.docs(c["checks"])
            return "Any \(p("min_pass", 1)) of \(checks.count): \(checks.map { confirmationLabel($0, timeframe) }.joined(separator: " or "))"
        default:
            let kind = Doc.str(c["kind"])
            return kind.isEmpty ? "Unknown check" : kind
        }
    }

    // "Order flow agrees" reads the live exchange buying and selling, which only Bitcoin has.
    static func liveFlowMarket(_ symbol: String) -> Bool { symbol.trimmingCharacters(in: .whitespaces).uppercased().hasPrefix("BTC") }
    /// No markets means every market, gold included.
    public static func flowAllowed(_ strategy: JSONDoc) -> Bool { let m = symbols(strategy); return !m.isEmpty && m.allSatisfy(liveFlowMarket) }
    static let flowBitcoinOnly = "Order flow agrees is for Bitcoin only: other markets have no live exchange order flow."
    static let flowHint = "Reads live Bitcoin order flow. Without it the strategy is switched off and you are told; tests estimate it from volume."
    static func maxFlowBars(_ timeframe: String) -> Double { min(50, max(1, (86_400 / (seconds[timeframe] ?? 3600)).rounded(.down))) }
    static func flowProblem(_ strategy: JSONDoc) -> String? {
        let flows = Doc.docs(strategy["confirmations"]).filter { Doc.str($0["kind"]) == "flow" }
        guard !flows.isEmpty else { return nil }
        guard flowAllowed(strategy) else {
            return "Order flow agrees needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as the only market, or remove this check."
        }
        let tf = Doc.str(strategy["timeframe"]), most = maxFlowBars(tf)
        return flows.contains { Doc.num($0["bars"], 3) > most } ? "Order flow agrees: at most \(Doc.plain(most)) candles on \(tf) (a day of live order flow)." : nil
    }
    static func confirmationChoices(_ strategy: JSONDoc, _ current: String) -> [(String, String)] {
        confirmationKinds.filter { $0.0 != "flow" || current == "flow" || flowAllowed(strategy) }
    }

    private static func higherOrSame(_ tf: String, _ strategyTf: String) -> Bool {
        if tf.isEmpty { return true }
        guard let t = seconds[tf], let s = seconds[strategyTf] else { return false }
        return t >= s && t.truncatingRemainder(dividingBy: s) == 0
    }

    public static func confirmationProblem(_ c: JSONDoc, _ timeframe: String) -> String? {
        let missing = Double.nan
        func tfProblem(_ tf: String) -> String? {
            higherOrSame(tf, timeframe) ? nil : "\(tf) must be \(timeframe) or a higher timeframe it divides into."
        }
        func n(_ key: String, _ fallback: Double) -> Double { Doc.num(c[key], fallback) }
        switch Doc.str(c["kind"]) {
        case "ema_trend":
            let fast = n("fast", missing), slow = n("slow", missing)
            if !Doc.whole(fast) || !Doc.whole(slow) || fast < 1 || slow <= fast || slow > 500 {
                return "Use a fast EMA of 1 or more, below the slow one, and a slow EMA of at most 500."
            }
            return tfProblem(Doc.str(c["timeframe"]))
        case "rsi":
            let period = n("period", 14), low = n("min", missing), high = n("max", missing)
            if !Doc.whole(period) || period < 2 || period > 200 || !(low >= 0) || !(high <= 100) || !(low < high) {
                return "Use an RSI period of 2 to 200 and a band from 0 to 100, its low below its high."
            }
            return nil
        case "atr_band":
            let period = n("period", 14), low = n("min_pips", missing), high = n("max_pips", missing)
            if !Doc.whole(period) || period < 1 || period > 200 || !(low >= 0) || !(high >= 0) || (high > 0 && high <= low) {
                return "Use an ATR period of 1 to 200, pips of 0 or more, and a most above the least (0 means no limit)."
            }
            return nil
        case "htf_bias":
            let tf = Doc.str(c["timeframe"])
            return tf.isEmpty ? "Choose the bigger timeframe." : tfProblem(tf)
        case "near_level", "away_from_level", "away_from_opposing_fvg":
            let most = n("max_atr", missing)
            if !(most > 0 && most <= 20) { return "Use a distance above 0 and at most 20 ATR." }
            return Doc.str(c["kind"]) == "away_from_opposing_fvg" ? tfProblem(Doc.str(c["timeframe"])) : nil
        case "flow":
            let bars = n("bars", 3)
            return Doc.whole(bars) && bars >= 1 && bars <= 50 ? nil : "Add up 1 to 50 candles."
        case "volume":
            let back = n("lookback", 20), times = n("min", 1.5)
            return Doc.whole(back) && back >= 5 && back <= 200 && times >= 1 && times <= 10 ? nil : "Use an average of 5 to 200 candles and 1 to 10 times it."
        case "in_order_block": return blockProblem(c)
        case "rsi_divergence":
            let p = n("period", 14), l = n("lookback", 40), r = n("recent", 10)
            return p >= 2 && p <= 100 && l >= 10 && l <= 300 && r >= 1 && r + 3 < l ? nil
                : "Use RSI of 2 to 100 candles and a look back of 10 to 300, longer than the recent window."
        default: return nil
        }
    }
    private static func blockProblem(_ e: JSONDoc) -> String? {
        let pivot = Doc.num(e["pivot"], 2), age = Doc.num(e["max_age"], 120)
        return Doc.whole(pivot) && pivot >= 1 && pivot <= 20 && Doc.whole(age) && age >= 5 && age <= 2000
            ? nil : "Use swings of 1 to 20 candles and blocks 5 to 2,000 candles old."
    }

    static func setConfirmations(_ strategy: JSONDoc, _ list: [JSONDoc]) -> JSONDoc {
        list.isEmpty ? Doc.without(strategy, "confirmations") : Doc.with(strategy, "confirmations", list)
    }
    public static func addConfirmation(_ strategy: JSONDoc, _ kind: String = "ema_trend") -> JSONDoc {
        let list = Doc.docs(strategy["confirmations"])
        return list.count >= maxConfirmations ? strategy : setConfirmations(strategy, list + [defaultConfirmation(kind, Doc.str(strategy["timeframe"]))])
    }
    public static func removeConfirmation(_ strategy: JSONDoc, _ index: Int) -> JSONDoc {
        setConfirmations(strategy, Doc.docs(strategy["confirmations"]).enumerated().filter { $0.offset != index }.map(\.element))
    }
    public static func setConfirmation(_ strategy: JSONDoc, _ index: Int, _ c: JSONDoc) -> JSONDoc {
        setConfirmations(strategy, Doc.docs(strategy["confirmations"]).enumerated().map { $0.offset == index ? c : $0.element })
    }

    // MARK: - exits

    public enum ExitPart: String, CaseIterable {
        case breakeven, trail, level, pyramid, candles, average, after, partials
        var title: String {
            switch self {
            case .breakeven: return "Move stop to break-even"
            case .trail: return "Trail the stop"
            case .level: return "Stop the target short of a day/week/month level"
            case .pyramid: return "Add with the trade"
            case .candles: return "Stop behind recent candles"
            case .average: return "Close past an average"
            case .after: return "Close after a number of candles"
            case .partials: return "Take partials"
            }
        }
        var line: String {
            switch self {
            case .breakeven: return "Moves the stop to the entry, plus the lock, once the trade is this many R ahead."
            case .trail: return "Follows price at this distance once the trade is this many R ahead; it only tightens."
            case .level: return "Brings the target in to just before the first previous day, week or month level on the way."
            case .pyramid: return "Adds to a winning trade each time it moves this many R further, keeping the whole basket\u{2019}s risk within the first trade\u{2019}s."
            case .candles: return "Keeps the stop at the lowest low of the last this many candles (highest high for a sell). It only ever moves closer."
            case .average: return "Closes the trade once a candle closes past the average of the last this many closes, in the trade\u{2019}s favour."
            case .after: return "Closes the trade at the close of this many candles after it opened, win or lose."
            case .partials: return "Closes part of the trade at set profits, nearest first, each once."
            }
        }
    }
    static let exitDefaults: JSONDoc = ["breakeven_r": 0, "lock_r": 0.05, "trail_after_r": 0, "trail_atr": 1, "target_at_level": false, "level_min_r": 0.5, "level_buffer_atr": 0.1]
    static let pyramidDefaults: JSONDoc = ["step_r": 1, "max_adds": 2, "require_protected": true, "lot_rule": ["rule": "same"]]
    static let maxPartials = 4
    static let exitsNote = "Exits set here replace the account\u{2019}s break-even and trailing for this strategy. With none on, the account\u{2019}s rules manage its trades."

    static func exits(_ strategy: JSONDoc) -> JSONDoc { exitDefaults.merging(Doc.obj(strategy["exits"])) { _, own in own } }

    public static func exitOn(_ strategy: JSONDoc, _ part: ExitPart) -> Bool {
        guard strategy["exits"] != nil else { return false }
        let e = exits(strategy)
        switch part {
        case .breakeven: return Doc.num(e["breakeven_r"]) > 0
        case .trail: return Doc.num(e["trail_after_r"]) > 0
        case .level: return Doc.isTrue(e["target_at_level"])
        case .pyramid: return Doc.has(e, "pyramid")
        case .candles: return Doc.num(e["trail_bars"]) > 0
        case .average: return Doc.num(e["close_past_average"]) > 0
        case .after: return Doc.num(e["exit_after_bars"]) > 0
        case .partials: return !RawJSON.list(e["partials"]).isEmpty
        }
    }
    /// The first one on starts from the engine's defaults; the last one off
    /// hands the trades back to the account's rules.
    public static func setExit(_ strategy: JSONDoc, _ part: ExitPart, on: Bool) -> JSONDoc {
        let now = strategy["exits"] == nil ? exitDefaults : Doc.obj(strategy["exits"])
        func put(_ key: String, _ value: Any) -> JSONDoc { on ? Doc.with(now, key, value) : Doc.without(now, key) }
        let next: JSONDoc
        switch part {
        case .breakeven: next = Doc.with(now, "breakeven_r", on ? 1 : 0)
        case .trail: next = Doc.with(now, "trail_after_r", on ? 1.5 as Any : 0 as Any)
        case .level: next = Doc.with(now, "target_at_level", on)
        case .pyramid: next = put("pyramid", pyramidDefaults)
        case .candles: next = put("trail_bars", 20)
        case .average: next = put("close_past_average", 5)
        case .after: next = put("exit_after_bars", 5)
        case .partials: next = put("partials", [["at_r": 1, "close_pct": 50]])
        }
        let candidate = Doc.with(strategy, "exits", next)
        if !on && !ExitPart.allCases.contains(where: { exitOn(candidate, $0) }) { return Doc.without(strategy, "exits") }
        return candidate
    }
    static func setExitField(_ strategy: JSONDoc, _ key: String, _ value: Any) -> JSONDoc {
        Doc.with(strategy, "exits", Doc.with(Doc.obj(strategy["exits"]), key, value))
    }
    static func setPyramid(_ strategy: JSONDoc, _ key: String, _ value: Any) -> JSONDoc {
        setExitField(strategy, "pyramid", Doc.with(Doc.obj(Doc.obj(strategy["exits"])["pyramid"]), key, value))
    }
    static func partials(_ strategy: JSONDoc) -> [JSONDoc] { Doc.docs(Doc.obj(strategy["exits"])["partials"]) }
    /// One more step, a little further on than the last.
    static func addPartial(_ strategy: JSONDoc) -> JSONDoc {
        let now = partials(strategy)
        let left = 100 - now.reduce(0) { $0 + Doc.num($1["close_pct"]) }
        guard now.count < maxPartials, left > 0 else { return strategy }
        let step: JSONDoc = ["at_r": RawJSON.wire(Doc.num(now.last?["at_r"]) + 1), "close_pct": RawJSON.wire(min(50, left))]
        return setExitField(strategy, "partials", now + [step])
    }
    static func removePartial(_ strategy: JSONDoc, _ index: Int) -> JSONDoc {
        let left = partials(strategy).enumerated().filter { $0.offset != index }.map(\.element)
        return left.isEmpty ? setExit(strategy, .partials, on: false) : setExitField(strategy, "partials", left)
    }
    static func setPartial(_ strategy: JSONDoc, _ index: Int, _ key: String, _ value: Any) -> JSONDoc {
        setExitField(strategy, "partials", partials(strategy).enumerated().map { $0.offset == index ? Doc.with($0.element, key, value) : $0.element })
    }

    public static func exitsProblem(_ value: Any?) -> String? {
        guard let value else { return nil }
        let e = exitDefaults.merging(Doc.obj(value)) { _, own in own }
        func n(_ key: String) -> Double { Doc.num(e[key], .nan) }
        let be = n("breakeven_r"), lock = n("lock_r"), after = n("trail_after_r"), trail = n("trail_atr"), least = n("level_min_r"), buffer = n("level_buffer_atr")
        if ![be, lock, after, trail, least, buffer].allSatisfy({ $0.isFinite && $0 >= 0 }) { return "Every exit number must be 0 or more." }
        if be > 20 || after > 20 || least > 20 { return "Break-even, trailing start and the level distance are at most 20R." }
        if be > 0 && lock >= be { return "The stop must lock in less than the break-even distance, or it would sit beyond the price." }
        if after > 0 && !(trail > 0 && trail <= 20) { return "Use a trailing distance above 0 and at most 20 ATR." }
        if buffer > 5 { return "Stop the target at most 5 ATR short of the level." }
        for (key, words, low) in [("trail_bars", "Stop behind recent candles", 2.0), ("close_past_average", "Close past an average", 2.0), ("exit_after_bars", "Close after", 1.0)] where e[key] != nil {
            let v = n(key)
            if !(v == 0 || (Doc.whole(v) && v >= low && v <= 250)) { return "\(words): \(Doc.plain(low)) to 250 candles." }
        }
        if Doc.has(e, "pyramid") {
            let p = Doc.obj(e["pyramid"]), step = Doc.num(p["step_r"], 1), adds = Doc.num(p["max_adds"], 2)
            if !(step > 0 && step <= 20) || !Doc.whole(adds) || adds < 1 || adds > 10 { return "Use a step above 0 and at most 20R, and 1 to 10 adds." }
            let lot = Doc.obj(p["lot_rule"])
            if Doc.str(lot["rule"]) == "scale" {
                let factor = Doc.num(lot["factor"], .nan)
                if !(factor > 0 && factor <= 10) { return "Scale each add by more than 0 and at most 10 times." }
            }
            if Doc.has(p, "lock_r") {
                let keep = Doc.num(p["lock_r"], .nan)
                if !(keep >= 0 && keep <= 10) { return "Lock profit on every add: keep 0 to 10R." }
            }
        }
        let steps = Doc.docs(e["partials"])
        if steps.count > maxPartials { return "Take partials: at most \(maxPartials) steps." }
        var last = 0.0, total = 0.0
        for s in steps {
            let at = Doc.num(s["at_r"], .nan), close = Doc.num(s["close_pct"], .nan)
            if !(at > 0 && at <= 20) { return "Take partials: each step more than 0 and at most 20R." }
            if at <= last { return "Take partials: each step further on than the one before." }
            if !(close > 0 && close <= 100) { return "Take partials: close more than 0% and at most 100%." }
            last = at
            total += close
        }
        return total > 100 + 1e-9 ? "Take partials: the steps close at most 100% in all." : nil
    }

    // MARK: - run mode

    public static func runMode(_ strategy: JSONDoc) -> RunMode {
        !Doc.isTrue(strategy["enabled"]) ? .off : Doc.isTrue(strategy["alert"]) ? .alert : .auto
    }
    /// An older document without `alert` keeps none.
    public static func setRunMode(_ strategy: JSONDoc, _ mode: RunMode) -> JSONDoc {
        switch mode {
        case .off: return Doc.with(strategy, "enabled", false)
        case .alert: return Doc.with(Doc.with(strategy, "enabled", true), "alert", true)
        case .auto:
            let on = Doc.with(strategy, "enabled", true)
            return strategy["alert"] == nil ? on : Doc.with(on, "alert", false)
        }
    }

    // MARK: - stop and target

    static let stopModes = [("atr", "ATR distance"), ("pips", "Fixed pips"), ("last_swing", "Behind the signal candle"), ("swing", "Beyond the last swing"),
                            ("level", "Beyond the nearest level"), ("structure_break", "Beyond the swing before the break")]
    static let structureLevels = [("sr", "Support and resistance"), ("period", "Day/week/month levels"), ("session", "Session highs and lows"),
                                  ("swing", "Swing highs and lows"), ("fvg", "Fair value gaps")]
    static let structuralStops = ["swing", "level", "structure_break"]
    static let structureNote = "Stops and targets at structure are trusted after entry: no break-even or trailing moves them unless you set them in Exits."
    /// The engine's own target for a strategy saved without one.
    static let fallbackTargetR = 6.0

    static func stopMode(_ strategy: JSONDoc) -> String {
        let m = Doc.str(Doc.obj(strategy["stop"])["mode"])
        return m.isEmpty ? "last_swing" : m
    }
    static func defaultStop(_ mode: String) -> JSONDoc {
        switch mode {
        case "atr": return ["mode": mode, "multiple": 1.5]
        case "pips": return ["mode": mode, "pips": 20]
        case "swing": return ["mode": mode, "pad_atr": 0.1, "pad_pips": 0, "lookback": 48, "min_stop_atr": 0.25, "max_stop_atr": 6]
        case "level": return ["mode": mode, "kinds": ["sr", "period", "session"], "pad_atr": 0.1, "pad_pips": 0, "min_stop_atr": 0.25, "max_stop_atr": 6]
        case "structure_break": return ["mode": mode, "pad_atr": 0.1, "pad_pips": 0, "lookback": 120, "min_stop_atr": 0.25, "max_stop_atr": 6]
        default: return ["mode": "last_swing", "pad_atr": 0.25]
        }
    }
    public static func chooseStop(_ strategy: JSONDoc, _ mode: String) -> JSONDoc {
        Doc.str(Doc.obj(strategy["stop"])["mode"]) == mode ? strategy : Doc.with(strategy, "stop", defaultStop(mode))
    }
    static func nextLevel(_ strategy: JSONDoc) -> Bool { Doc.str(Doc.obj(strategy["target"])["mode"]) == "next_level" }
    /// R multiple removes `target`; the next level writes the engine's defaults.
    public static func chooseTarget(_ strategy: JSONDoc, nextLevel want: Bool) -> JSONDoc {
        if nextLevel(strategy) == want { return strategy }
        return want ? Doc.with(strategy, "target", ["mode": "next_level", "kinds": ["sr", "period", "session", "swing"], "min_r": 1, "buffer_atr": 0.1,
                                                    "buffer_pips": 0, "fallback_r": 0] as JSONDoc) : Doc.without(strategy, "target")
    }
    private static func ownR(_ strategy: JSONDoc) -> Bool { Doc.str(Doc.obj(strategy["target"])["mode"]) == "r_multiple" }
    public static func targetR(_ strategy: JSONDoc) -> Double {
        ownR(strategy) ? Doc.num(Doc.obj(strategy["target"])["r"], 2) : Doc.num(strategy["tp_r"])
    }
    static func setTargetR(_ strategy: JSONDoc, _ r: Any) -> JSONDoc { ownR(strategy) ? setTarget(strategy, "r", r) : Doc.with(strategy, "tp_r", r) }
    static func setTarget(_ strategy: JSONDoc, _ key: String, _ value: Any) -> JSONDoc { Doc.with(strategy, "target", Doc.with(Doc.obj(strategy["target"]), key, value)) }
    static func setStop(_ strategy: JSONDoc, _ key: String, _ value: Any) -> JSONDoc { Doc.with(strategy, "stop", Doc.with(Doc.obj(strategy["stop"]), key, value)) }
    static func atStructure(_ strategy: JSONDoc) -> Bool { structuralStops.contains(Doc.str(Doc.obj(strategy["stop"])["mode"])) || nextLevel(strategy) }

    public static func stopProblem(_ value: Any?) -> String? {
        let stop = Doc.obj(value), mode = Doc.str(stop["mode"])
        func v(_ key: String, _ fallback: Double) -> Double { stop[key] == nil ? fallback : Doc.num(stop[key], .nan) }
        switch mode {
        case "atr": return Doc.num(stop["multiple"], .nan) > 0 ? nil : "Use an ATR multiple above 0."
        case "pips": return Doc.num(stop["pips"], .nan) > 0 ? nil : "Use a stop above 0 pips."
        case "last_swing": return v("pad_atr", 0) >= 0 ? nil : "Use a pad of 0 ATR or more."
        default: break
        }
        guard structuralStops.contains(mode) else { return nil }
        let pad = v("pad_atr", 0.1)
        if !(pad >= 0) || !(v("pad_pips", 0) >= 0) { return "Use pads of 0 or more." }
        if pad > 5 { return "Use a pad of at most 5 ATR." }
        let low = v("min_stop_atr", 0.25), high = v("max_stop_atr", 6)
        if !(low >= 0 && high > low && high <= 50) { return "The shortest stop must be 0 ATR or more and below the longest, at most 50 ATR." }
        if mode != "level" {
            let back = v("lookback", mode == "swing" ? 48 : 120)
            if !Doc.whole(back) || back < 1 || back > 1000 { return "Look back 1 to 1,000 candles." }
        } else if stop["kinds"] != nil && RawJSON.list(stop["kinds"]).isEmpty { return "Choose at least one kind of level." }
        return nil
    }
    public static func targetProblem(_ value: Any?) -> String? {
        guard let value, !(value is NSNull) else { return nil }
        let t = Doc.obj(value)
        func v(_ key: String, _ fallback: Double) -> Double { t[key] == nil ? fallback : Doc.num(t[key], .nan) }
        if Doc.str(t["mode"]) == "r_multiple" { let r = v("r", 2); return r > 0 && r <= 20 ? nil : "Use a target above 0 and at most 20 times the risk." }
        guard Doc.str(t["mode"]) == "next_level" else { return nil }
        if t["kinds"] != nil && RawJSON.list(t["kinds"]).isEmpty { return "Choose at least one kind of level for the target." }
        let least = v("min_r", 1), buffer = v("buffer_atr", 0.1), other = v("fallback_r", 0)
        if ![least, buffer, v("buffer_pips", 0), other].allSatisfy({ $0 >= 0 }) { return "Every target number must be 0 or more." }
        if least > 20 || other > 20 { return "The least reward and the fallback are at most 20R." }
        return buffer > 5 ? "Stop the target at most 5 ATR short of the level." : nil
    }

    private static func kindWords(_ value: Any?, _ fallback: [String]) -> String {
        let names = ["sr": "support or resistance", "period": "day/week/month level", "session": "session high or low", "swing": "swing", "fvg": "fair value gap"]
        return (value is [Any] ? Doc.words(value) : fallback).map { names[$0] ?? $0 }.joined(separator: ", ")
    }
    public static func stopWords(_ value: Any?) -> String {
        let stop = Doc.obj(value)
        func n(_ key: String, _ fallback: Double = 0) -> String { Doc.plain(Doc.num(stop[key], fallback)) }
        let pips = Doc.num(stop["pad_pips"])
        let pad = "\(n("pad_atr", 0.1)) ATR\(pips > 0 ? " + \(Doc.plain(pips)) pips" : "") pad"
        switch Doc.str(stop["mode"]) {
        case "atr": return "Stop \(n("multiple")) ATR away"
        case "pips": return "Stop \(n("pips")) pips away"
        case "last_swing", "": return "Stop behind the signal candle, \(n("pad_atr", 0.25)) ATR pad"
        case "swing": return "Stop beyond the last swing (\(n("lookback", 48)) candles back), \(pad)"
        case "level": return "Stop beyond the nearest \(kindWords(stop["kinds"], ["sr", "period", "session"])), \(pad)"
        case "structure_break": return "Stop beyond the swing before the break (\(n("lookback", 120)) candles back), \(pad)"
        default: return "Stop: \(Doc.str(stop["mode"]))"
        }
    }
    /// Where an entry aims by itself when no target is set; nil when it needs one.
    static func ownAim(_ strategy: JSONDoc) -> String? {
        let entry = Doc.obj(strategy["entry"])
        if Doc.has(strategy, "target") || (anyTrigger(strategy) && !Doc.docs(strategy["also"]).isEmpty) { return nil }
        switch Doc.str(entry["kind"]) {
        case "failed_break": return Doc.str(entry["aim"]) == "mid" ? "the middle of the broken range" : "the other end of the broken range"
        case "level_cluster": return Doc.str(entry["aim"]) == "next_line" ? "the next line" : "the next cluster, else the next line"
        case "double_pattern": return Doc.str(entry["way"]) == "second_top" ? "the middle line" : "the pattern\u{2019}s height"
        case "vwap": return Doc.str(entry["mode"]) == "fade" ? "VWAP" : nil
        default: return nil
        }
    }
    public static func targetWords(_ strategy: JSONDoc) -> String {
        let t = Doc.obj(strategy["target"])
        if nextLevel(strategy) {
            let other = Doc.num(t["fallback_r"])
            return "target at the next \(kindWords(t["kinds"], ["sr", "period", "session", "swing"])) at least \(Doc.plain(Doc.num(t["min_r"], 1)))R away"
                + (other > 0 ? ", else \(Doc.plain(other))R" : ", else no trade")
        }
        let r = targetR(strategy)
        if r <= 0, let aim = ownAim(strategy) { return "target \(aim)" }
        return "target \(Doc.plain(r > 0 ? r : fallbackTargetR))R"
    }

    // MARK: - entry guards

    struct GuardField { var key: String, label: String, line: String, low: Double, high: Double, whole = false }
    static let guardFields = [
        GuardField(key: "spread_guard_k", label: "Skip when the spread is over (times usual)", line: "Skips an entry while the spread is this many times its usual size at that hour. 0 is off.", low: 1, high: 20),
        GuardField(key: "open_guard_minutes", label: "Wait after the market reopens (minutes)", line: "No entries this soon after a weekend or holiday reopening. 0 is off.", low: 1, high: 1440, whole: true),
        GuardField(key: "gap_guard_atr", label: "Skip after a reopening gap over (ATR)", line: "No entries soon after the market reopens with a gap this wide. 0 is off.", low: 0.1, high: 20),
        GuardField(key: "vol_target_pct", label: "Size to a yearly swing of (% of equity)", line: "Sizes trades from the market\u{2019}s recent swings instead of the risk percent. 0 is off.", low: 0.1, high: 100),
        GuardField(key: "vol_max_leverage", label: "Largest trade (times equity)", line: "Caps one trade at this many times your equity. 0 is off.", low: 0.1, high: 100),
        GuardField(key: "tick_vol_guard_k", label: "Skip a tick burst over (times usual swing)", line: "Skips an entry while the last half hour of ticks moves this many times the usual. 0 is off.", low: 1, high: 20),
    ]
    static let rolloverLine = "No entries from 16:55 to 17:10 New York time, when spreads widen at the daily rollover."
    static func setGuard(_ strategy: JSONDoc, _ key: String, _ value: Any) -> JSONDoc {
        Doc.isFalse(value) || RawJSON.number(value) == 0 ? Doc.without(strategy, key) : Doc.with(strategy, key, value)
    }
    static func guardsChanged(_ strategy: JSONDoc) -> Int {
        guardFields.filter { Doc.num(strategy[$0.key]) != 0 }.count + (Doc.isTrue(strategy["rollover_guard"]) ? 1 : 0)
    }
    static func guardsProblem(_ strategy: JSONDoc) -> String? {
        for f in guardFields {
            let v = Doc.num(strategy[f.key])
            if !(v == 0 || (v >= f.low && v <= f.high)) || (f.whole && !Doc.whole(v)) {
                return "\(f.label.components(separatedBy: " (").first ?? f.label): 0 (off) or \(Doc.plain(f.low)) to \(Doc.plain(f.high))."
            }
        }
        return nil
    }

    // MARK: - what is wrong, step by step

    /// `step` counts from 1; 7 is every step.
    public static func problems(_ strategy: JSONDoc, step: Int) -> [String] {
        var out: [String] = []
        let tf = Doc.str(strategy["timeframe"])
        func add(_ words: String?) { if let words { out.append(words) } }
        switch step {
        case 1:
            if !timeframes.contains(tf) { out.append("Choose a timeframe.") }
            if symbols(strategy).isEmpty { out.append("Choose at least one market.") }
        case 2:
            let also = Doc.docs(strategy["also"])
            if also.count > maxAlso { out.append("Use at most \(maxAlso) more triggers.") }
            if also.contains(where: { Doc.str($0["kind"]) == "deterministic" }) { out.append("A fixed model can only be the main trigger.") }
            let within = strategy["within_bars"] == nil ? 0 : Doc.num(strategy["within_bars"], .nan)
            if !Doc.whole(within) || within < 0 || within > Double(maxWithinBars) { out.append("Use 1 to \(maxWithinBars) candles.") }
            for e in triggers(strategy) {
                switch Doc.str(e["kind"]) {
                case "level_bounce":
                    let touches = Doc.num(e["min_touches"], .nan)
                    if !(Doc.whole(touches) && touches >= 1) { out.append("A level needs 1 touch or more.") }
                case "trend_line_break": if !(Doc.num(e["min_score"], .nan) >= 0) { out.append("Use a trend line score of 0 or more.") }
                case "vwap":
                    let band = Doc.num(e["band"])
                    if !(band >= 0 && band <= 4) { out.append("Use a VWAP band of 0 to 4 deviations.") }
                    else if Doc.str(e["mode"]) == "fade" && band < 1 { out.append("A VWAP fade needs a band at least 1 deviation from VWAP.") }
                case "order_block": add(blockProblem(e))
                case "ma_cross": add(maCrossProblem(e))
                case "research": add(setupProblem(e["model"], tf, symbols(strategy)))
                default: break
                }
            }
        case 3:
            let list = Doc.docs(strategy["confirmations"])
            if list.count > maxConfirmations { out.append("Use at most \(maxConfirmations) confirmations.") }
            for (i, c) in list.enumerated() { if let p = confirmationProblem(c, tf) { out.append("Confirmation \(i + 1): \(p)") } }
            add(flowProblem(strategy))
        case 4:
            add(stopProblem(strategy["stop"]))
            add(targetProblem(strategy["target"]))
            let tp = Doc.num(strategy["tp_r"], .nan)
            if !(tp >= 0 && tp <= 20) { out.append("Use a target of up to 20 times the risk.") }
            else if tp == 0 && !nextLevel(strategy) && !ownR(strategy) && ownAim(strategy) == nil { out.append("Every strategy needs a target: set how many times the risk.") }
            if Doc.str(Doc.obj(strategy["entry"])["kind"]) == "deterministic", structuralStops.contains(stopMode(strategy)) || strategy["target"] != nil {
                out.append("A fixed model keeps its own stop and target: choose another stop or the R multiple.")
            }
        case 5: add(exitsProblem(strategy["exits"]))
        case 6:
            let session = Doc.obj(strategy["session"])
            func minute(_ value: Any?) -> Bool { let m = Doc.num(value, .nan); return Doc.whole(m) && m >= 0 && m <= 1440 }
            if !minute(session["start_minute"]) || !minute(session["end_minute"]) { out.append("Session times are minutes of the broker day, 0 to 1440.") }
            let risk = Doc.num(strategy["risk_pct"], .nan), most = Doc.num(strategy["max_positions"], .nan), wait = Doc.num(strategy["cooldown_bars"], .nan)
            if !(risk >= 0 && risk <= 100) { out.append("Use a risk of 0 to 100% per trade.") }
            if !(Doc.whole(most) && most >= 1) { out.append("Allow at least 1 open trade.") }
            if !(Doc.whole(wait) && wait >= 0) { out.append("Use a pause of 0 candles or more.") }
            if !(Doc.num(strategy["daily_loss_stop"], .nan) >= 0) { out.append("Use a daily loss stop of 0 or more.") }
            add(guardsProblem(strategy))
        default: for s in 1...6 { out += problems(strategy, step: s) }
        }
        return out
    }

    // MARK: - the summary

    static let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    /// Minutes of the day as "07:30".
    public static func clock(_ minute: Double) -> String {
        let m = Int(min(max(minute.isFinite ? minute : 0, 0), 1440))
        return String(format: "%02d:%02d", (m / 60) % 24, m % 60)
    }
    public static func hoursWords(_ strategy: JSONDoc) -> String {
        let session = Doc.obj(strategy["session"])
        let on = RawJSON.list(session["days"]).map { RawJSON.bool($0) == true }
        let named = days.enumerated().filter { $0.offset < on.count && on[$0.offset] }.map(\.element)
        let start = Doc.num(session["start_minute"]), end = Doc.num(session["end_minute"])
        let when = session["uk_hours"] is [Any] ? "chosen UK hours" : start == end ? "all day" : "\(clock(start)) to \(clock(end)) broker time"
        return "\(named.isEmpty ? "Every day" : named.joined(separator: " ")) \u{00B7} \(when)"
    }
    public static func exitWords(_ strategy: JSONDoc) -> String {
        guard strategy["exits"] != nil else { return "Exits: the account\u{2019}s break-even and trailing" }
        let e = exits(strategy)
        func n(_ key: String) -> String { Doc.plain(Doc.num(e[key])) }
        var parts: [String] = []
        if exitOn(strategy, .breakeven) { parts.append("break-even at \(n("breakeven_r"))R") }
        if exitOn(strategy, .trail) { parts.append("trail after \(n("trail_after_r"))R by \(n("trail_atr")) ATR") }
        if exitOn(strategy, .level) { parts.append("target stops short of a day/week/month level") }
        if exitOn(strategy, .partials) {
            parts.append(partials(strategy).map { "close \(Doc.plain(Doc.num($0["close_pct"])))% at \(Doc.plain(Doc.num($0["at_r"])))R" }.joined(separator: ", "))
        }
        if exitOn(strategy, .pyramid) {
            let p = Doc.obj(e["pyramid"])
            parts.append("add every \(Doc.plain(Doc.num(p["step_r"], 1)))R, up to \(Doc.plain(Doc.num(p["max_adds"], 2))) adds")
        }
        if exitOn(strategy, .candles) { parts.append("stop follows the last \(n("trail_bars")) candles\u{2019} low (high for a sell)") }
        if exitOn(strategy, .average) { parts.append("close once a candle closes past the \(n("close_past_average"))-candle average") }
        if exitOn(strategy, .after) { parts.append("close after \(n("exit_after_bars")) candle\(Doc.num(e["exit_after_bars"]) == 1 ? "" : "s")") }
        return "Exits: \(parts.isEmpty ? "none" : parts.joined(separator: ", "))"
    }
    public static func summary(_ strategy: JSONDoc) -> [String] {
        let tf = Doc.str(strategy["timeframe"]), markets = symbols(strategy), all = triggers(strategy)
        var lines = ["\(markets.isEmpty ? "All markets" : markets.joined(separator: ", ")) \u{00B7} \(tf.isEmpty ? "no timeframe" : tf)"]
        let names = all.map(entryLabel).joined(separator: "; ")
        if all.count == 1 { lines.append("Enters on: \(names)") }
        else if anyTrigger(strategy) { lines.append("Enters on any of: \(names)") }
        else { lines.append("Enters when all of these happen within \(Doc.plain(max(1, Doc.num(strategy["within_bars"])))) candles: \(names)") }
        let checks = Doc.docs(strategy["confirmations"])
        lines.append(checks.isEmpty ? "No confirmations" : "Only when: \(checks.map { confirmationLabel($0, tf) }.joined(separator: "; "))")
        lines.append("\(stopWords(strategy["stop"])) \u{00B7} \(targetWords(strategy))")
        lines.append(exitWords(strategy))
        lines.append(hoursWords(strategy))
        let loss = Doc.num(strategy["daily_loss_stop"])
        func n(_ key: String) -> String { Doc.plain(Doc.num(strategy[key])) }
        lines.append("Risk \(n("risk_pct"))% a trade \u{00B7} up to \(n("max_positions")) open \u{00B7} \(n("cooldown_bars")) candles between trades"
            + (loss > 0 ? " \u{00B7} stops for the day after losing \(Doc.plain(loss))" : ""))
        return lines
    }

    /// A new strategy, always switched off.
    public static func fresh(id: String, markets: [String]) -> JSONDoc {
        ["id": id, "name": "New strategy", "enabled": false, "symbols": markets, "timeframe": "M15", "entry": defaultEntry("structure_break"),
         "with_bias_only": true, "risk_pct": 0.5, "stop": defaultStop("last_swing"), "tp_r": 2,
         "session": ["start_minute": 0, "end_minute": 0, "days": [true, true, true, true, true, false, false]] as JSONDoc,
         "max_positions": 1, "cooldown_bars": 3, "daily_loss_stop": 0]
    }
}
