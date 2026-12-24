import Foundation

/// One strategy in the list, with how it is doing.
public struct LabRow: Identifiable {
    public var strategy: JSONDoc
    public var stats: JSONDoc
    /// Listed under the strategy it was split from.
    public var copy: Bool
    public var id: String { StrategyLab.id(strategy) }
    public var name: String { let n = Doc.str(strategy["name"]); return n.isEmpty ? id : n }
    public var mode: RunMode { StrategyBuilder.runMode(strategy) }

    public init(strategy: JSONDoc, stats: JSONDoc = [:], copy: Bool = false) { self.strategy = strategy; self.stats = stats; self.copy = copy }
}

/// The saved strategies as a list: order, edits, and what is said about each.
public enum StrategyLab {
    public static func id(_ strategy: JSONDoc) -> String { Doc.str(strategy["id"]) }
    public static func list(_ settings: JSONDoc) -> [JSONDoc] { Doc.docs(settings["strategies"]) }
    static func splitFrom(_ strategy: JSONDoc) -> String { Doc.str(strategy["split_from"]) }

    public static func newId() -> String { "s" + String(UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased().prefix(6)) }

    /// Each strategy in its saved order with its session copies straight after
    /// it. A copy whose original is gone stands on its own.
    public static func rows(_ list: [JSONDoc], stats: [JSONDoc] = []) -> [LabRow] {
        let ids = Set(list.map(id).filter { !$0.isEmpty })
        func row(_ s: JSONDoc, _ copy: Bool) -> LabRow { LabRow(strategy: s, stats: stats.first { id($0) == id(s) } ?? [:], copy: copy) }
        var out: [LabRow] = []
        for s in list {
            let from = splitFrom(s)
            if !from.isEmpty, ids.contains(from), from != id(s) { continue }
            out.append(row(s, false))
            if !id(s).isEmpty { out += list.filter { splitFrom($0) == id(s) && id($0) != id(s) }.map { row($0, true) } }
        }
        return out
    }
    /// The markets a ready-made strategy was tested on, its best first.
    public static func markets(of s: LibraryStrategy) -> [String] {
        StrategyBuilder.once(s.results.sorted { ($0.rank, $0.totalR) > ($1.rank, $1.totalR) }.map(\.symbol) + s.byTimeframe.map(\.symbol))
    }
    public static func hasCopies(_ strategy: JSONDoc, _ list: [JSONDoc]) -> Bool {
        !id(strategy).isEmpty && list.contains { splitFrom($0) == id(strategy) }
    }
    public static func isCopy(_ strategy: JSONDoc) -> Bool { !splitFrom(strategy).isEmpty }

    // MARK: - edits, always on the engine's live settings

    /// Adds the strategy, or replaces the one with its id. One that is on has its markets watched too.
    public static func saving(_ strategy: JSONDoc, in settings: JSONDoc) -> JSONDoc {
        var all = list(settings)
        if let i = all.firstIndex(where: { id($0) == id(strategy) }) { all[i] = strategy } else { all.append(strategy) }
        let next = Doc.with(settings, "strategies", all)
        guard StrategyBuilder.runMode(strategy) != .off else { return next }
        return Doc.with(next, "symbols", StrategyBuilder.once(Doc.words(settings["symbols"]) + StrategyBuilder.symbols(strategy)))
    }
    public static func removing(_ gone: String, from settings: JSONDoc) -> JSONDoc {
        Doc.with(settings, "strategies", list(settings).filter { id($0) != gone })
    }
    /// Changes only the switch of the strategy as it is saved now.
    public static func switching(_ which: String, to mode: RunMode, in settings: JSONDoc) throws -> JSONDoc {
        guard let now = list(settings).first(where: { id($0) == which }) else { throw ConnectionProblem("This strategy is no longer on the account. Nothing was changed.") }
        return saving(StrategyBuilder.setRunMode(now, mode), in: settings)
    }
    /// A switched-off copy under a new id.
    public static func duplicate(_ strategy: JSONDoc, id: String = newId()) -> JSONDoc {
        var copy = Doc.without(strategy, "evidence", "split_from")
        copy["id"] = id
        copy["name"] = String("Copy of \(Doc.str(strategy["name"]))".prefix(60))
        copy["enabled"] = false
        copy["alert"] = false
        return copy
    }
    /// A switched-off copy that trades only these UK hours.
    public static func hoursCopy(_ strategy: JSONDoc, _ mask: [Int], id: String = newId()) -> JSONDoc {
        var copy = duplicate(strategy, id: id)
        let name = Doc.str(strategy["name"])
        copy["name"] = String("\(name.isEmpty ? "Strategy" : name), best hours".prefix(60))
        var session = Doc.obj(strategy["session"])
        session["start_minute"] = 0
        session["end_minute"] = 0
        session["days"] = mask.map { ($0 & 31) != 0 }
        session["uk_hours"] = mask.map { $0 & 31 }
        copy["session"] = session
        return copy
    }

    // MARK: - words

    static let waitingForFlow = "Waiting for enough live order flow to cover its check."

    /// How it is doing now. The mark and the word say it; colour only repeats it.
    public static func status(_ row: LabRow, armed: Bool) -> (text: String, caution: Bool) {
        let flow = Doc.str(row.stats["live_flow"]), blocked = Doc.str(row.stats["blocked"]), open = Doc.num(row.stats["open"])
        if row.mode == .off {
            if Doc.str(row.stats["notice"]).isEmpty { return ("\u{25CB} Off", false) }
            return (flow == "live" ? "\u{25B2} Off \u{00B7} live order flow is back" : "\u{25B2} Off \u{00B7} no live order flow", true)
        }
        if flow == "starting" || blocked == waitingForFlow { return ("\u{25B2} On \u{00B7} waiting for live order flow", true) }
        if row.mode == .alert { return ("\u{25C6} Alert \u{00B7} tells you, places nothing itself", false) }
        if !armed { return ("\u{25B2} On, but the account is disarmed", true) }
        if blocked == "Unproven" { return ("\u{25B2} Held by the quality gate", true) }
        return open > 0 ? ("\u{25CF} Running \u{00B7} \(Doc.plain(open)) open", false) : ("\u{25CF} Waiting for a signal", false)
    }
    /// What the engine said about it, if anything needs saying.
    public static func notes(_ row: LabRow) -> [String] {
        var out: [String] = []
        let notice = Doc.str(row.stats["notice"]), blocked = Doc.str(row.stats["blocked"])
        if !notice.isEmpty { out.append(notice) }
        if row.mode != .off, !blocked.isEmpty, blocked != "NoSignalOnClosedBar", blocked != "Unproven" {
            out.append(blocked == waitingForFlow ? blocked : "Last skipped a signal: \(blockWords(blocked)).")
        }
        return out
    }
    /// "Open ▼ −78.12 GBP · Closed today ▲ +3.00 GBP"
    public static func results(_ row: LabRow, currency: String) -> String {
        var out: [String] = []
        if Doc.num(row.stats["open"]) > 0 { out.append("Open \(Format.money(Doc.num(row.stats["floating"]), currency: currency))") }
        let today = Doc.num(row.stats["realised_today"])
        if abs(today) >= 0.005 { out.append("Closed today \(Format.money(today, currency: currency))") }
        return out.joined(separator: " \u{00B7} ")
    }
    /// "1 of 3 won" over the last 30 days.
    public static func record(_ row: LabRow) -> String {
        let closed = Doc.num(row.stats["closed"])
        return closed > 0 ? "\(Doc.plain(Doc.num(row.stats["wins"]))) of \(Doc.plain(closed)) won" : "\u{2014}"
    }

    public static func blockWords(_ code: String) -> String {
        switch code {
        case "OutOfSession": return "outside its hours"
        case "MaxPositions": return "already at its position limit"
        case "Cooldown": return "still waiting after a trade"
        case "DailyLossStop": return "stopped for the day"
        case "DailyTargetReached": return "the day\u{2019}s target reached"
        case "NoStop": return "no valid stop"
        case "Unaffordable": return "risk too small for the minimum lot"
        case "Disabled": return "switched off"
        case "SpreadTooWide": return "spread too wide for the stop"
        case "HistoryGap": return "an hour missing from its history"
        case "Unproven": return "held by the quality gate"
        case "NoStructure": return "no swing or level to put the stop beyond"
        case "StopOutsideBand": return "the stop at structure was too near or too far"
        case "NoTarget": return "no level far enough away for the target"
        default: return code
        }
    }

    /// Asked once before a strategy trades real money by itself.
    public static func turnOnWords(_ row: LabRow, armed: Bool) -> String {
        "It places real trades on this account by itself, on every closed \(Doc.str(row.strategy["timeframe"])) candle, with its stop and target at the broker. "
            + "It stays inside the account\u{2019}s risk cap and daily loss limit."
            + (armed ? "" : " The account is disarmed: nothing trades until you arm it.")
    }
    public static func removeWords(_ name: String) -> String {
        "\(name) stops and is removed from this account. Trades it already placed stay open with their stop and target."
    }
}

// MARK: - starting one from words or Pine

/// What the engine read. Nothing is saved until the person saves it.
public struct StrategyReading {
    public struct Line: Equatable { public var text: String; public var isDefault: Bool }
    public var strategy: JSONDoc?
    public var read: [Line]
    public var unread: [String]

    public static let wordsLine = "Say how it should trade. We show what we read, and what we did not."
    public static let pineLine = "Simple strategies convert. We list what could not be converted."
    public static let unreadHeading = "Not understood \u{2014} nothing was taken from these"
    public static let saveHint = "A new strategy always starts switched off. Turn it on from its page after you have read the test."
    public static func none(pine: Bool) -> String {
        pine ? "This could not be converted. Your script is still here to edit."
            : "We could not read a strategy from this. Nothing was taken. Your words are still here to edit."
    }
    public static let examples: [(label: String, text: String)] = [
        ("Gold H1 BOS and confirm", "Gold H1 BOS with strong close, room, higher timeframe bias, target 2.5R, breakeven at 1R"),
        ("Gold M30 sweep", "Gold M30 liquidity sweep, strong close, target 2.5R, breakeven at 1R"),
        ("EURUSD H1 London BOS", "EURUSD H1 BOS with strong close, London session only, target 2.5R, risk 0.5%"),
        ("NAS100 H1 FVG", "Nasdaq H1 fair value gap retest with higher timeframe bias, target 2.5R"),
        ("BTC M15 9/21 EMA", "Bitcoin M15 9 and 21 EMA crossover, stop 2 ATR, target 3R, risk 0.5%"),
    ]

    private static func clean(_ value: Any?) -> [String] { Doc.words(value).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty } }

    public static func parse(_ answer: JSONDoc, pine: Bool) -> StrategyReading {
        let mark = "(default)"
        let read = clean(answer[pine ? "notes" : "read_back"]).map { line -> Line in
            guard line.hasPrefix(mark) else { return Line(text: line, isDefault: false) }
            let rest = line.dropFirst(mark.count).trimmingCharacters(in: .whitespaces)
            return Line(text: "Default: \(rest). You can change it in the next step.", isDefault: true)
        }
        let unread = clean(answer[pine ? "not_convertible" : "unread"]).map { !pine || $0.hasPrefix("Can't convert") ? $0 : "Can\u{2019}t convert: \($0)" }
        // It always comes in as a new one, switched off, whatever was sent.
        var strategy = answer["strategy"] as? JSONDoc
        strategy?["id"] = StrategyLab.newId()
        strategy?["enabled"] = false
        strategy?["alert"] = false
        return StrategyReading(strategy: strategy, read: read, unread: unread)
    }
}

// MARK: - ready-made strategies

/// What one ready-made strategy did on one market and timeframe.
public struct LibraryResult: Equatable, Identifiable {
    public var symbol = "", label = "", timeframe = "", verdict = "", costs = ""
    public var trades = 0.0, wins = 0.0, totalR = 0.0, profitFactor = 0.0, drawdownR = 0.0, firstR = 0.0, secondR = 0.0
    public var from = 0.0, to = 0.0
    public var curve: [Double] = []
    public var proven = false
    public var id: String { "\(symbol) \(timeframe)" }

    init(_ d: JSONDoc) {
        symbol = Doc.str(d["symbol"]); label = Doc.str(d["label"]); timeframe = Doc.str(d["timeframe"]); verdict = Doc.str(d["verdict"]); costs = Doc.str(d["costs"])
        trades = Doc.num(d["trades"]); wins = Doc.num(d["wins"]); totalR = Doc.num(d["total_r"]); profitFactor = Doc.num(d["profit_factor"])
        drawdownR = Doc.num(d["max_drawdown_r"]); firstR = Doc.num(d["first_half_r"]); secondR = Doc.num(d["second_half_r"])
        from = Doc.num(d["from"]); to = Doc.num(d["to"])
        curve = RawJSON.list(d["curve"]).compactMap { RawJSON.number($0) }
        proven = Doc.isTrue(d["proven"])
    }
    var rank: Int { proven ? 2 : verdict == "holds" ? 1 : 0 }

    public var verdictWords: String {
        switch verdict {
        case "proven": return "\u{25CF} Passed unseen data"
        case "unproven": return "\u{25B2} Unverified"
        case "holds": return "\u{25CF} Held both halves"
        case "mixed": return "\u{25B2} Held one half"
        case "loses": return "\u{25BC} Lost"
        case "no_history": return "\u{25CB} No history yet"
        default: return "\u{25CB} Too few trades"
        }
    }
    public var costWords: String {
        switch costs {
        case "spread, swap and commission": return "After the spread, swap and commission."
        case "spread and swap": return "After the spread and swap. No commission."
        case "spread": return "After the spread. No swap or commission."
        default: return "After the spread."
        }
    }
    public var numbers: String {
        let won = trades > 0 ? "\(Int((wins * 100 / trades).rounded()))% won" : "none won"
        return "\(BacktestWords.r(totalR)) \u{00B7} \(Doc.plain(trades)) trades \u{00B7} \(won) \u{00B7} profit factor \(Format.number(profitFactor)) \u{00B7} deepest drop \(BacktestWords.r(-abs(drawdownR)))"
    }
    public var halves: String { "First half \(BacktestWords.r(firstR)) \u{00B7} second half \(BacktestWords.r(secondR))" }
}

public struct LibraryStrategy: Identifiable {
    public var id: String, name: String, family: String, line: String, origin: String, timeframe: String
    public var how: [String], timeframes: [String], markets: [String]
    public var results: [LibraryResult], byTimeframe: [LibraryResult]
    public var strategy: JSONDoc
    public var variants: [String: JSONDoc]

    init(_ d: JSONDoc) {
        id = Doc.str(d["id"]); name = Doc.str(d["name"]); family = Doc.str(d["family"]); line = Doc.str(d["line"]); origin = Doc.str(d["origin"])
        timeframe = Doc.str(d["timeframe"]); how = Doc.words(d["how"]); timeframes = Doc.words(d["timeframes"]); markets = Doc.words(d["markets"])
        results = Doc.docs(d["results"]).map(LibraryResult.init); byTimeframe = Doc.docs(d["by_timeframe"]).map(LibraryResult.init)
        strategy = Doc.obj(d["strategy"])
        variants = Doc.obj(d["variants"]).compactMapValues { $0 as? JSONDoc }
        if timeframes.isEmpty { timeframes = [timeframe] }
    }
    public var all: [LibraryResult] { byTimeframe.isEmpty ? results : byTimeframe }
    /// What the card leads with: one that passed, else one that held, else its best.
    public var lead: LibraryResult? { results.max { ($0.rank, $0.totalR) < ($1.rank, $1.totalR) } }

    /// A timeframe is offered on several markets only where every one of them was tested on it.
    public func timeframes(for picked: [String]) -> [String] {
        guard !byTimeframe.isEmpty else { return timeframes }
        return timeframes.filter { tf in picked.allSatisfy { m in byTimeframe.contains { $0.symbol == m && $0.timeframe == tf } } }
    }

    /// Ready to save on these markets, always on Alert: a ready-made strategy never starts on Auto.
    public func made(on symbols: [String], timeframe tf: String, id: String = StrategyLab.newId()) -> JSONDoc {
        var out = variants[tf] ?? strategy
        out["id"] = id
        out["name"] = String((symbols.count == 1 ? "\(name) (\(symbols[0]))" : name).prefix(60))
        out["symbols"] = symbols
        out["enabled"] = true
        out["alert"] = true
        let weekends = symbols.contains(where: StrategyBuilder.tradesWeekends)
        out["session"] = Doc.with(Doc.obj(out["session"]), "days", [true, true, true, true, true, weekends, weekends])
        return out
    }
}

public struct StrategyLibrary {
    public enum Sort: String, CaseIterable {
        case best = "Best on unseen data", highest = "Highest R", factor = "Profit factor", calm = "Smallest drop", busy = "Most trades"
    }
    public struct Filter: Equatable {
        public var query = "", asset = "", market = "", timeframe = "", status = ""
        public var sort = Sort.best
        public init() {}
    }
    public static let assets = [("", "All"), ("metals", "Metals"), ("indices", "Indices"), ("forex", "Forex"), ("crypto", "Crypto")]
    public static let statuses = [("", "Any result"), ("passed", "Passed unseen data"), ("holds", "Held both halves"), ("confirmed", "Has confirmations"),
                                  ("positive", "Made money"), ("unverified", "Unverified"), ("loses", "Lost somewhere")]
    public static let notProven = "Unverified: it did not pass testing on unseen data after costs. Use it on Alert, or test it on your own market first."

    public var strategies: [LibraryStrategy]
    public var labels: [String: String]
    public var note: String

    public init(_ answer: JSONDoc) {
        strategies = Doc.docs(answer["strategies"]).map(LibraryStrategy.init)
        labels = Dictionary(Doc.docs(answer["markets"]).map { (Doc.str($0["symbol"]), Doc.str($0["label"])) }, uniquingKeysWith: { a, _ in a })
        note = Doc.str(answer["note"])
    }

    static func asset(_ symbol: String) -> String {
        switch symbol.uppercased() {
        case "XAUUSD", "XAGUSD": return "metals"
        case "BTCUSD", "ETHUSD": return "crypto"
        case "NAS100", "GER40", "SP500", "US30", "UK100", "JP225": return "indices"
        default: return "forex"
        }
    }
    public func label(_ symbol: String) -> String { labels[symbol].flatMap { $0.isEmpty ? nil : $0 } ?? symbol }
    /// Every market with a result, in the library's own order.
    public func markets(asset: String) -> [String] {
        StrategyBuilder.once(strategies.flatMap { $0.all.map(\.symbol) }).filter { asset.isEmpty || Self.asset($0) == asset }
    }
    public var timeframes: [String] { StrategyBuilder.timeframes.filter { tf in strategies.contains { $0.timeframes.contains(tf) } } }

    static func slice(_ s: LibraryStrategy, _ f: Filter) -> [LibraryResult] {
        s.all.filter { (f.market.isEmpty || $0.symbol == f.market) && (f.asset.isEmpty || asset($0.symbol) == f.asset) && (f.timeframe.isEmpty || $0.timeframe == f.timeframe) }
    }
    static func isConfirmed(_ s: LibraryStrategy) -> Bool {
        !Doc.docs(s.strategy["confirmations"]).isEmpty || (!Doc.docs(s.strategy["also"]).isEmpty && !StrategyBuilder.anyTrigger(s.strategy))
    }

    public func shown(_ f: Filter) -> [LibraryStrategy] {
        let typed = f.query.lowercased().split(whereSeparator: \.isWhitespace)
        let found = strategies.filter { s in
            let part = Self.slice(s, f)
            if part.isEmpty && !(f.market.isEmpty && f.asset.isEmpty && f.timeframe.isEmpty) { return false }
            let hay = ([s.name, s.family, s.line, s.origin] + s.timeframes + s.all.flatMap { [$0.symbol, label($0.symbol)] }).joined(separator: " ").lowercased()
            guard typed.allSatisfy({ hay.contains($0) }) else { return false }
            switch f.status {
            case "passed": return part.contains(where: \.proven)
            case "holds": return part.contains { $0.rank > 0 }
            case "confirmed": return Self.isConfirmed(s)
            case "positive": return part.contains { $0.verdict != "no_history" && $0.totalR > 0 && $0.trades >= 10 }
            case "unverified": return !part.isEmpty && !part.contains(where: \.proven)
            case "loses": return part.contains { $0.verdict == "loses" }
            default: return true
            }
        }
        func score(_ s: LibraryStrategy) -> [Double] {
            let part = Self.slice(s, f).filter { $0.verdict != "no_history" }
            switch f.sort {
            case .best:
                let top = part.max { ($0.rank, $0.profitFactor, $0.totalR) < ($1.rank, $1.profitFactor, $1.totalR) }
                return [Double(part.filter(\.proven).count), Double(part.filter { $0.verdict == "holds" }.count), top?.profitFactor ?? 0, top?.totalR ?? -1e9]
            case .highest: return [part.map(\.totalR).max() ?? -1e9]
            case .factor: return [part.filter { $0.trades > 0 }.map(\.profitFactor).max() ?? 0]
            case .calm: return [-(part.filter { $0.trades >= 10 }.map(\.drawdownR).min() ?? 1e9)]
            case .busy: return [part.map(\.trades).max() ?? 0]
            }
        }
        return found.map { (s: $0, score: score($0)) }.enumerated()
            .sorted { a, b in
                for (x, y) in zip(a.element.score, b.element.score) where x != y { return x > y }
                return a.offset < b.offset
            }
            .map { $0.element.s }
    }
}

/// A set of ready-made strategies for one market, or one the finder tried.
public struct TestedSetup: Identifiable {
    public var id: String
    public var name: String, family: String, line: String
    public var result: LibraryResult
    public var holds: Bool
    public var strategy: JSONDoc

    public var badge: String { holds ? "\u{25CF} Held both halves" : result.totalR > 0 ? "\u{25B2} Made money overall" : "\u{25BC} Lost" }

    /// Its strategy as a new one on this broker's market, on Alert.
    public func made(broker: [String], id: String = StrategyLab.newId()) -> JSONDoc {
        var out = strategy
        out["id"] = id
        out["symbols"] = StrategyBuilder.symbols(strategy).map { broker.isEmpty ? $0 : BrandSymbols.resolve($0, broker: broker) ?? $0 }
        out["enabled"] = true
        out["alert"] = true
        return out
    }
}

public struct MarketPack: Identifiable {
    public var symbol: String, label: String
    public var tested: Double, totalR: Double, factor: Double, dropR: Double
    public var curve: [Double]
    /// Those the pack loads together.
    public var members: [TestedSetup]
    public var setups: [TestedSetup]
    public var id: String { symbol }

    public static let note = "These made money after spread and swap in both halves of their history and in the last 30% held back. That is not proof. Each starts on Alert."

    public static func parse(_ answer: JSONDoc) -> [MarketPack] {
        Doc.docs(answer["packs"]).map { p in
            let setups = Doc.docs(p["setups"]).map { s in
                TestedSetup(id: "\(Doc.str(s["library_id"])) \(Doc.str(s["timeframe"]))", name: Doc.str(s["name"]), family: Doc.str(s["family"]), line: Doc.str(s["line"]),
                            result: LibraryResult(s), holds: Doc.isTrue(s["holds"]), strategy: Doc.obj(s["strategy"]))
            }
            let ids = Doc.words(p["pack_ids"])
            let raw = Doc.docs(p["setups"]).map { Doc.str($0["library_id"]) }
            let members = zip(setups, raw).filter { ids.contains($0.1) || ids.contains(StrategyLab.id($0.0.strategy)) }.map(\.0)
            return MarketPack(symbol: Doc.str(p["symbol"]), label: Doc.str(p["label"]), tested: Doc.num(p["total_tested"]), totalR: Doc.num(p["pack_total_r"]),
                              factor: Doc.num(p["pack_avg_pf"]), dropR: Doc.num(p["pack_max_dd_r"]),
                              curve: RawJSON.list(p["pack_curve"]).compactMap { RawJSON.number($0) }, members: members, setups: setups)
        }
    }
}

/// "AI finder": several strategies made for a goal, each tested on the broker's own candles.
public struct StrategyFinder {
    public var summary: String
    public var best: Int?
    public var found: [TestedSetup]

    public static let styles: [(String, String)] = [("auto", "Any style"), ("smooth", "Smooth"), ("trend", "Trend"), ("breakout", "Breakout"), ("reversal", "Reversal"), ("scalp", "Scalp")]
    public static let goals: [(label: String, prompt: String, symbol: String, timeframe: String)] = [
        ("Smooth gold, London", "Smooth low drawdown Gold London session trend", "XAUUSD", "H1"),
        ("Gold New York sweep", "Gold New York liquidity sweep and structure shift", "XAUUSD", "M30"),
        ("Bitcoin trend", "Bitcoin trend following with trailing stop and high R:R", "BTCUSD", "H4"),
        ("DAX breakout", "DAX London range breakout with higher timeframe filter", "GER40", "H1"),
        ("NAS100 momentum", "Nasdaq NY session FVG retest and momentum trend", "NAS100", "H1"),
        ("EURUSD swing", "EURUSD London swing trend with steady risk", "EURUSD", "H4"),
    ]
    public static func body(prompt: String, symbol: String, timeframe: String, style: String, risk: Double) -> JSONDoc {
        ["prompt": prompt, "symbol": symbol, "timeframe": timeframe, "style": style, "risk_pct": RawJSON.wire(risk)]
    }
    public static func parse(_ answer: JSONDoc) -> StrategyFinder {
        let list = Doc.docs(answer["candidates"])
        return StrategyFinder(summary: Doc.str(answer["summary"]), best: RawJSON.number(answer["best_index"]).flatMap { Int(exactly: $0) }, found: list.enumerated().map { i, c in
            TestedSetup(id: "\(i)", name: Doc.str(c["label"]), family: Doc.str(c["style_tag"]), line: Doc.str(c["why"]), result: LibraryResult(c),
                        holds: Doc.isTrue(c["holds"]), strategy: Doc.obj(c["strategy"]))
        })
    }
}
