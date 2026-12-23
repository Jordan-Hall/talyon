import Foundation

/// One setting of a study: a number, a choice of words, or on and off.
public enum SettingValue: Equatable, ExpressibleByIntegerLiteral, ExpressibleByFloatLiteral, ExpressibleByBooleanLiteral, ExpressibleByStringLiteral {
    case number(Double), text(String), on(Bool)
    public init(integerLiteral value: Int) { self = .number(Double(value)) }
    public init(floatLiteral value: Double) { self = .number(value) }
    public init(booleanLiteral value: Bool) { self = .on(value) }
    public init(stringLiteral value: String) { self = .text(value) }
    /// Nil for anything that is not one of the three.
    public init?(json value: Any?) {
        if let on = RawJSON.bool(value) { self = .on(on) } else if let n = RawJSON.number(value) { self = .number(n) } else if let t = value as? String { self = .text(t) } else { return nil }
    }
    public var json: Any {
        switch self {
        case let .number(n): return RawJSON.wire(n)
        case let .text(t): return t
        case let .on(b): return b
        }
    }
    public var number: Double? { if case let .number(n) = self { return n } else { return nil } }
}

/// What each study is set to: its lengths and multiples. Only what differs from
/// the usual setting is kept, in the same shape as the web
/// (web/src/chart/studySettings.ts).
public struct StudySettings: Equatable {
    /// By study, then by setting, also the ones only another app uses.
    public var values: [String: [String: SettingValue]]

    public init(_ values: [String: [String: SettingValue]] = [:]) { self.values = values }
    public var json: [String: Any] { values.mapValues { $0.mapValues(\.json) } }

    /// In the order they are shown.
    static let specs: [(key: String, fields: [(name: String, usual: Double)])] = [
        ("ema20", [("period", 20)]), ("ema50", [("period", 50)]), ("ema200", [("period", 200)]), ("sma20", [("period", 20)]),
        ("bollinger", [("period", 20), ("deviations", 2)]), ("supertrend", [("period", 10), ("multiplier", 3)]),
        ("rsi", [("period", 14)]), ("macd", [("fast", 12), ("slow", 26), ("signal", 9)]), ("atr", [("period", 14)]),
    ]
    private static let words = ["period": "Length, in candles", "multiplier": "Distance, in ATRs", "deviations": "Width, in deviations",
                                "fast": "Fast length", "slow": "Slow length", "signal": "Signal length", "step": "Step", "max_step": "Largest step",
                                "tenkan": "Conversion line", "kijun": "Base line", "senkou_b": "Second cloud line",
                                "bb_period": "Bollinger length", "bb_mult": "Bollinger width", "kc_period": "Keltner length", "kc_mult": "Keltner width",
                                "k_period": "Length, in candles", "d_period": "Signal length", "smooth": "Smoothing", "rsi_period": "RSI length",
                                "stoch_period": "Stochastic length", "k_smooth": "Smoothing", "d_smooth": "Signal smoothing",
                                "width": "Candles each side of a turn", "tolerance": "How close counts as equal, in ATRs",
                                "mode": "How they are worked out", "weekly": "Weekly instead of daily"]
    private static let choices = ["mode": ["classic", "fibonacci", "camarilla"]]
    /// Fractions; every other number counts candles.
    private static let fractions: Set<String> = ["multiplier", "deviations", "step", "max_step", "bb_mult", "kc_mult", "tolerance"]

    public struct Field: Equatable, Identifiable {
        public var name: String, label: String, value: SettingValue, usual: SettingValue, fraction: Bool
        /// What there is to choose from, for words.
        public var options: [String]
        public var id: String { name }
    }

    /// Whether this setting can take that value: the same kind as its usual one, and in reach.
    public static func usable(_ name: String, _ value: SettingValue, usual: SettingValue) -> Bool {
        switch (value, usual) {
        case let (.number(n), .number):
            guard n.isFinite, n > 0 else { return false }
            return fractions.contains(name) ? n <= 100 : n == n.rounded() && n <= 500
        case let (.text(t), .text): return choices[name]?.contains(t) ?? false
        case (.on, .on): return true
        default: return false
        }
    }

    private static func spec(_ key: String, _ usual: [String: SettingValue]?) -> [(name: String, usual: SettingValue)] {
        if let own = specs.first(where: { $0.key == key }) { return own.fields.map { ($0.name, .number($0.usual)) } }
        // Words with nothing to choose from are for the engine alone.
        return (usual ?? [:]).filter { if case .text = $0.value { return choices[$0.key] != nil } else { return true } }.sorted { $0.key < $1.key }.map { ($0.key, $0.value) }
    }

    /// What can be set on a study, as it is set now. `usual` is for the
    /// engine's own studies, which say what they take.
    public func fields(_ key: String, usual: [String: SettingValue]? = nil) -> [Field] {
        StudySettings.spec(key, usual).map { f in
            let own = values[key]?[f.name]
            let good = own.map { StudySettings.usable(f.name, $0, usual: f.usual) } ?? false
            return Field(name: f.name, label: StudySettings.words[f.name] ?? f.name.replacingOccurrences(of: "_", with: " "),
                         value: good ? own! : f.usual, usual: f.usual, fraction: StudySettings.fractions.contains(f.name), options: StudySettings.choices[f.name] ?? [])
        }
    }

    public func value(_ key: String, _ name: String, usual: Double = 14) -> Double {
        fields(key, usual: [name: .number(usual)]).first { $0.name == name }?.value.number ?? usual
    }

    public func whole(_ key: String, _ name: String = "period", usual: Double = 14) -> Int { Int(value(key, name, usual: usual)) }

    /// With one study's setting changed. Nil when that value cannot be used.
    public func setting(_ key: String, _ name: String, to value: SettingValue, usual: [String: SettingValue]? = nil) -> StudySettings? {
        guard let field = StudySettings.spec(key, usual).first(where: { $0.name == name }), StudySettings.usable(name, value, usual: field.usual) else { return nil }
        var next = self
        var own = values[key] ?? [:]
        own[name] = value == field.usual ? nil : value
        next.values[key] = own.isEmpty ? nil : own
        return next
    }

    /// Back to how it comes. What only another app sets on it stays.
    public func reset(_ key: String, usual: [String: SettingValue]? = nil) -> StudySettings {
        let mine = Set(StudySettings.spec(key, usual).map(\.name))
        var next = self
        let rest = (values[key] ?? [:]).filter { !mine.contains($0.key) }
        next.values[key] = rest.isEmpty ? nil : rest
        return next
    }

    /// Why a study cannot be set this way beside the others, or nil.
    public func clash(_ key: String, on overlays: Set<String>) -> String? {
        if key == "macd", value(key, "fast") >= value(key, "slow") { return "The fast length has to be shorter than the slow one." }
        let same = ["ema20", "ema50", "ema200"].first { key.hasPrefix("ema") && $0 != key && overlays.contains($0) && whole($0) == whole(key) }
        return same == nil ? nil : "\(name(key)) is on the chart already."
    }

    /// Its name with the length it has now: EMA 34.
    public func name(_ key: String) -> String {
        func n(_ field: String) -> String { Format.volume(value(key, field)) }
        switch key {
        case "ema20", "ema50", "ema200": return "EMA \(n("period"))"
        case "sma20": return "SMA \(n("period"))"
        case "bollinger": return "Bollinger \(n("period")), \(n("deviations"))"
        case "supertrend": return "SuperTrend \(n("period")), \(n("multiplier"))"
        case "rsi": return "RSI \(n("period"))"
        case "atr": return "ATR \(n("period"))"
        case "macd": return "MACD \(n("fast")), \(n("slow")), \(n("signal"))"
        case "vwap": return "VWAP"
        case "volume": return "Volume"
        case "levels": return "Day highs and lows"
        default: return key.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    static func isName(_ key: String) -> Bool {
        !key.isEmpty && key != "__proto__" && key.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_") }
    }

    static func parse(_ value: Any?) -> StudySettings {
        var out: [String: [String: SettingValue]] = [:]
        for (key, raw) in RawJSON.dict(value) where isName(key) {
            let own = RawJSON.dict(raw).filter { isName($0.key) }.compactMapValues { SettingValue(json: $0) }
            if !own.isEmpty { out[key] = own }
        }
        return StudySettings(out)
    }
}
