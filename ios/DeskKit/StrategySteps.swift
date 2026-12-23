import Foundation

/// One box of a builder step.
public struct FieldGroup: Identifiable {
    public var id: String
    public var title: String
    public var note: String?
    public var fields: [DocField]
    /// What the strategy becomes when this box is removed, and what the button says.
    public var remove: (label: String, result: JSONDoc)?
    /// What the strategy becomes when one more is added inside this box.
    public var add: (label: String, result: JSONDoc)?
    /// Closed until asked for.
    public var folded: Bool

    init(_ id: String, _ title: String, note: String? = nil, folded: Bool = false, _ fields: [DocField]) {
        self.id = id; self.title = title; self.note = note; self.fields = fields; self.folded = folded
    }
}

/// What each step of the builder asks, as data. The order and the words are the web's.
public enum StrategySteps {
    private typealias B = StrategyBuilder

    /// The boxes of one step (1 to 6). `watched` is the account's markets.
    public static func groups(_ s: JSONDoc, step: Int, watched: [String]) -> [FieldGroup] {
        switch step {
        case 1: return markets(s, watched)
        case 2: return triggers(s)
        case 3: return confirmations(s)
        case 4: return stopAndTarget(s)
        case 5: return exits(s)
        case 6: return session(s)
        default: return []
        }
    }

    private static func markets(_ s: JSONDoc, _ watched: [String]) -> [FieldGroup] {
        let list = B.markets(watched: watched, s).map { ($0, $0) }
        return [
            FieldGroup("name", "Name and timeframe", [
                .text("name", "Name", Doc.str(s["name"])) { Doc.with(s, "name", $0) },
                .choice("timeframe", "Timeframe", Doc.str(s["timeframe"]), B.timeframes.map { ($0, $0) }) { Doc.with(s, "timeframe", $0) },
            ]),
            FieldGroup("markets", "Markets", note: "Tick the markets it trades. It never trades one you have not ticked.", [
                .many("symbols", "Markets", B.symbols(s), list) { Doc.with(s, "symbols", $0) },
            ]),
        ]
    }

    // MARK: - triggers

    private static func triggers(_ s: JSONDoc) -> [FieldGroup] {
        let all = B.triggers(s)
        var out: [FieldGroup] = all.enumerated().map { i, entry in
            var g = FieldGroup("trigger\(i)", (i == 0 ? "Main trigger" : "Trigger \(i + 1)") + " \u{00B7} " + B.entryLabel(entry),
                               triggerFields(s, entry, main: i == 0, id: "t\(i).") { B.setTrigger(s, i, $0) })
            if i > 0 { g.remove = ("Remove trigger", B.removeTrigger(s, i)) }
            return g
        }
        if all.count > 1 {
            var fields: [DocField] = [.choice("combine", "With more than one trigger", B.anyTrigger(s) ? "any" : "all", [("all", "All of these"), ("any", "Any of these")]) {
                B.setCombine(s, any: $0 == "any")
            }]
            if !B.anyTrigger(s) {
                fields.append(.number("within", "All within (candles)", Doc.num(s["within_bars"]), max: Double(B.maxWithinBars), whole: true,
                                      note: "0 or 1 candle means they all fire on the same candle.") { B.setWithinBars(s, $0) })
            }
            out.append(FieldGroup("combine", "How they combine", fields))
        }
        out.append(FieldGroup("bias", "Market bias", [
            .on("bias", "Follow market bias only", !Doc.isFalse(s["with_bias_only"])) { Doc.with(s, "with_bias_only", $0) },
        ]))
        if all.count <= B.maxAlso { out[out.count - 1].add = ("Add another trigger", B.addTrigger(s)) }
        return out
    }

    private static func triggerFields(_ s: JSONDoc, _ e: JSONDoc, main: Bool, id: String, _ put: @escaping (JSONDoc) -> JSONDoc) -> [DocField] {
        let kind = Doc.str(e["kind"])
        func set(_ key: String) -> (Any) -> JSONDoc { { put(Doc.with(e, key, $0)) } }
        func number(_ label: String, _ key: String, _ fallback: Double, _ low: Double = 0, _ high: Double? = nil, whole: Bool = true) -> DocField {
            .number(id + key, label, Doc.num(e[key], fallback), min: low, max: high, whole: whole, set(key))
        }
        func on(_ label: String, _ key: String, _ value: Bool) -> DocField { .on(id + key, label, value) { put(Doc.with(e, key, $0)) } }
        func choice(_ label: String, _ key: String, _ value: String, _ options: [(String, String)]) -> DocField {
            .choice(id + key, label, value, options) { put(Doc.with(e, key, $0)) }
        }
        func own(_ key: String, _ fallback: String) -> String { let v = Doc.str(e[key]); return v.isEmpty ? fallback : v }

        var kinds = B.offered(B.entryKinds.filter { main || $0.kind == kind || (!$0.mainOnly && $0.kind != "vwap") }.map { ($0.kind, $0.label) }, kind)
        // An entry this builder cannot make still shows by name and stays as it is.
        if !kinds.contains(where: { $0.0 == kind }) { kinds.append((kind, B.entryLabel(e))) }
        var out: [DocField] = [.choice(id + "kind", main ? "Main trigger" : "Trigger", kind, kinds) { $0 == kind ? s : put(B.defaultEntry($0)) }]
        switch kind {
        case "structure_break": out.append(.many(id + "kinds", "Which breaks", Doc.words(e["kinds"]), B.structureKinds) { put(Doc.with(e, "kinds", $0)) })
        case "level_bounce": out.append(number("Touches the level needs", "min_touches", 2, 1))
        case "trend_line_break": out.append(number("Lowest trend line score", "min_score", 0.5, whole: false))
        case "research": out += setupFields(s, e, id: id, put)
        case "vwap":
            let mode = own("mode", "pullback"), band = Doc.num(e["band"])
            out.append(.choice(id + "mode", "How", mode, B.offered(B.vwapModes, mode)) {
                put(Doc.with(Doc.with(e, "mode", $0), "band", RawJSON.wire($0 == "fade" ? max(band, 2) : band)))
            })
            out.append(choice("VWAP from", "anchor", own("anchor", "day"), B.vwapAnchors))
            out.append(number("Band (deviations from VWAP)", "band", 0, mode == "fade" ? 1 : 0, 4, whole: false))
        case "double_pattern":
            out.append(choice("Way in", "way", own("way", "break"), B.mwWays))
            out.append(number("Tops this close (ATR)", "tolerance_atr", 0.3, 0.05, 3, whole: false))
            out.append(number("Tops above the line (ATR)", "depth_atr", 1, 0.2, 10, whole: false))
            out.append(number("Second top within (candles)", "lookback", 60, 10, 500))
        case "ma_cross":
            out.append(number("Fast average (candles)", "fast", 9, 1, 499))
            out.append(choice("Fast average", "fast_ma", own("fast_ma", "ema"), B.maTypes))
            out.append(number("Slow average (candles)", "slow", 21, 2, 500))
            out.append(choice("Slow average", "slow_ma", own("slow_ma", "ema"), B.maTypes))
            out.append(on("Take buys", "buy", !Doc.isFalse(e["buy"])))
            out.append(on("Take sells", "sell", !Doc.isFalse(e["sell"])))
        case "order_block":
            out.append(number("Oldest block (candles)", "max_age", 120, 5, 2000))
            out.append(number("Swing size (candles each side)", "pivot", 2, 1, 20))
            out.append(on("First return only", "fresh", !Doc.isFalse(e["fresh"])))
        case "smt":
            out.append(choice("Correlated peer", "peer", own("peer", "USDJPY"), B.smtPeers))
            out.append(number("Swing lookback (candles)", "lookback", 20, 5, 200))
            out.append(on("Inverse correlation (such as EUR/USD or gold against USD/JPY)", "inverted", Doc.isTrue(e["inverted"])))
            out.append(on("Require full engulfing candle", "require_full_engulfing", !Doc.isFalse(e["require_full_engulfing"])))
            out.append(on("Two-swing invalidation stop", "two_swing_stop", !Doc.isFalse(e["two_swing_stop"])))
            out.append(on("Require higher-timeframe FVG (IRL)", "require_htf_irl", !Doc.isFalse(e["require_htf_irl"])))
        default: break
        }
        return out
    }

    private static func setupFields(_ s: JSONDoc, _ e: JSONDoc, id: String, _ put: @escaping (JSONDoc) -> JSONDoc) -> [DocField] {
        let model = Doc.obj(e["model"]), setup = B.setup(e)
        var out: [DocField] = [.choice(id + "setup", "Setup", setup, B.setupChoices(Doc.str(s["timeframe"]), B.symbols(s), setup)) { put(B.chooseSetup(e, $0)) }]
        if setup == "session_breakout" {
            let start = B.openMinute(model), past = start.truncatingRemainder(dividingBy: 60), hour = (start / 60).rounded(.down)
            func begin(_ minute: Double) -> JSONDoc { put(B.setModel(e, "session_start_utc", RawJSON.wire(minute))) }
            let zone = Doc.str(model["session_zone"])
            out.append(.number(id + "hour", "Opens at (hour)", hour, max: 23, whole: true) { begin((RawJSON.number($0) ?? hour) * 60 + past) })
            out.append(.choice(id + "minute", "Minutes past the hour", Doc.plain(past), B.openMinutes) { begin(hour * 60 + (Double($0) ?? past)) })
            out.append(.choice(id + "zone", "On the clock of", zone.isEmpty ? "fixed" : zone, B.sessionZones) { put(B.setModel(e, "session_zone", $0)) })
        }
        for f in B.setupFields[setup] ?? [] {
            out.append(.number(id + f.key, f.label, Doc.num(model[f.key], f.engine), min: f.min, max: f.max, whole: f.whole) { put(B.setModel(e, f.key, $0)) })
        }
        return out
    }

    // MARK: - confirmations

    private static func confirmations(_ s: JSONDoc) -> [FieldGroup] {
        let list = Doc.docs(s["confirmations"]), tf = Doc.str(s["timeframe"])
        var out: [FieldGroup] = list.enumerated().map { i, c in
            var g = FieldGroup("check\(i)", B.confirmationLabel(c, tf), checkFields(s, c, id: "c\(i).") { B.setConfirmation(s, i, $0) })
            g.remove = ("Remove confirmation", B.removeConfirmation(s, i))
            return g
        }
        var last = FieldGroup("about", list.isEmpty ? "No confirmations" : "Every check must pass",
                              note: list.isEmpty ? "The trigger alone decides." : "Every check must pass on the signal candle, or the trade is not taken.",
                              B.flowAllowed(s) ? [] : [.words("flow", B.flowBitcoinOnly)])
        if list.count < B.maxConfirmations { last.add = ("Add confirmation", B.addConfirmation(s)) }
        out.append(last)
        return out
    }

    private static func checkFields(_ s: JSONDoc, _ c: JSONDoc, id: String, _ put: @escaping (JSONDoc) -> JSONDoc) -> [DocField] {
        let kind = Doc.str(c["kind"]), tf = Doc.str(s["timeframe"])
        let frames = B.timeframes.map { ($0, $0) }
        func number(_ label: String, _ key: String, _ fallback: Double, _ low: Double = 0, _ high: Double? = nil, whole: Bool = true) -> DocField {
            .number(id + key, label, Doc.num(c[key], fallback), min: low, max: high, whole: whole) { put(Doc.with(c, key, $0)) }
        }
        func choice(_ label: String, _ key: String, _ value: String, _ options: [(String, String)]) -> DocField {
            .choice(id + key, label, value, options) { put(Doc.with(c, key, $0)) }
        }
        var out: [DocField] = [.choice(id + "kind", "Check", kind, B.confirmationChoices(s, kind)) { $0 == kind ? s : put(B.defaultConfirmation($0, tf)) }]
        switch kind {
        case "ema_trend":
            out += [number("Fast EMA", "fast", 0, 1, 499), number("Slow EMA", "slow", 0, 2, 500),
                    choice("On timeframe", "timeframe", Doc.str(c["timeframe"]), [("", "The strategy\u{2019}s (\(tf.isEmpty ? "not set" : tf))")] + frames)]
        case "rsi":
            out += [number("RSI period", "period", 14, 2, 200), number("Lowest", "min", 0, 0, 100, whole: false), number("Highest", "max", 0, 0, 100, whole: false),
                    .on(id + "mirror", "Mirror the band for sells", !Doc.isFalse(c["mirror"])) { put(Doc.with(c, "mirror", $0)) }]
        case "atr_band":
            out += [number("ATR period", "period", 14, 1, 200), number("At least (pips)", "min_pips", 0, whole: false), number("At most (pips, 0 = no limit)", "max_pips", 0, whole: false)]
        case "htf_bias": out.append(choice("Bigger timeframe", "timeframe", Doc.str(c["timeframe"]), frames))
        case "near_level":
            out += [choice("Level", "levels", Doc.str(c["levels"]), B.capitalised(B.levelKinds)), number("Within (ATR)", "max_atr", 0, 0, 20, whole: false)]
        case "away_from_level": out.append(number("No level within (ATR)", "max_atr", 0, 0, 20, whole: false))
        case "away_from_opposing_fvg":
            out += [number("No opposing FVG within (ATR)", "max_atr", 1.5, 0, 20, whole: false),
                    choice("Also check timeframe", "timeframe", Doc.str(c["timeframe"]), [("", "Strategy timeframe only")] + frames)]
        case "candle": out.append(choice("Pattern", "pattern", Doc.str(c["pattern"]), B.capitalised(B.candlePatterns)))
        case "vwap_side":
            let anchor = Doc.str(c["anchor"])
            out.append(choice("VWAP from", "anchor", anchor.isEmpty ? "day" : anchor, B.vwapAnchors))
        case "flow":
            out += [number("Candles to add up", "bars", 3, 1, B.maxFlowBars(tf)), .words(id + "hint", B.flowProblem(Doc.with(s, "confirmations", [c])) ?? B.flowHint)]
        case "volume": out += [number("At least (\u{00D7} average)", "min", 1.5, 1, 10, whole: false), number("Average of (candles)", "lookback", 20, 5, 200)]
        case "rsi_divergence":
            out += [number("RSI period", "period", 14, 2, 100), number("Latest high within (candles)", "recent", 10, 1, 100), number("Against the (candles) before", "lookback", 40, 10, 300)]
        case "in_order_block": out += [number("Oldest block (candles)", "max_age", 120, 5, 2000), number("Swing size (candles each side)", "pivot", 2, 1, 20)]
        case "when_near":
            let need = Doc.obj(c["require"]), needKind = Doc.str(need["kind"]).isEmpty ? "candle" : Doc.str(need["kind"])
            let picked = c["zones"] is [Any] ? Doc.words(c["zones"]) : ["period_levels", "fvg"]
            // The last zone cannot be unticked: a check near nothing means nothing.
            out.append(.many(id + "zones", "Zones that need confirming", picked, B.capitalised(B.levelKinds)) { $0.isEmpty ? s : put(Doc.with(c, "zones", $0)) })
            out.append(number("Zone proximity (ATR)", "max_atr", 0.75, 0.1, 20, whole: false))
            out.append(.choice(id + "require", "Then require", needKind, B.confirmationChoices(s, needKind).filter { !["when_near", "any_of"].contains($0.0) }) {
                put(Doc.with(c, "require", B.defaultConfirmation($0, tf)))
            })
            if needKind == "candle" {
                let pattern = Doc.str(need["pattern"])
                out.append(.choice(id + "pattern", "Candle pattern", pattern.isEmpty ? "strong_close" : pattern, B.capitalised(B.candlePatterns)) {
                    put(Doc.with(c, "require", Doc.with(need, "pattern", $0)))
                })
            }
        case "any_of":
            let checks = Doc.docs(c["checks"])
            out += [number("At least (checks must pass)", "min_pass", 1, 1, Double(max(1, checks.count))),
                    .words(id + "list", checks.map { B.confirmationLabel($0, tf) }.joined(separator: " or "))]
        default: break
        }
        return out
    }

    // MARK: - stop and target

    private static func stopAndTarget(_ s: JSONDoc) -> [FieldGroup] {
        let stop = Doc.obj(s["stop"]), mode = B.stopMode(s), target = Doc.obj(s["target"])
        func sf(_ label: String, _ key: String, _ fallback: Double, _ low: Double = 0, _ high: Double? = nil, whole: Bool = false) -> DocField {
            .number("stop." + key, label, Doc.num(stop[key], fallback), min: low, max: high, whole: whole) { B.setStop(s, key, $0) }
        }
        func tf(_ label: String, _ key: String, _ fallback: Double, _ high: Double, note: String? = nil) -> DocField {
            .number("target." + key, label, Doc.num(target[key], fallback), max: high, note: note) { B.setTarget(s, key, $0) }
        }
        var first: [DocField] = [.choice("stop.mode", "Stop", mode, B.stopModes) { B.chooseStop(s, $0) }]
        switch mode {
        case "last_swing": first.append(sf("Pad beyond the candle (ATR)", "pad_atr", 0.25))
        case "atr": first.append(sf("Stop distance (ATR)", "multiple", 0))
        case "pips": first.append(sf("Stop distance (pips)", "pips", 0))
        case "swing", "level", "structure_break":
            first += [sf("Pad (ATR)", "pad_atr", 0.1, 0, 5), sf("Pad (pips)", "pad_pips", 0)]
            if mode == "level" {
                let picked = stop["kinds"] is [Any] ? Doc.words(stop["kinds"]) : ["sr", "period", "session"]
                first.append(.many("stop.kinds", "Levels the stop may sit beyond", picked, B.structureLevels) { B.setStop(s, "kinds", $0) })
            } else { first.append(sf("Look back (candles)", "lookback", mode == "swing" ? 48 : 120, 1, 1000, whole: true)) }
            first += [sf("Shortest stop (ATR)", "min_stop_atr", 0.25, 0, 50), sf("Longest stop (ATR)", "max_stop_atr", 6, 0, 50)]
        default: break
        }
        let next = B.nextLevel(s)
        var second: [DocField] = [.choice("target.mode", "Target", next ? "next_level" : "r_multiple", [("r_multiple", "R multiple"), ("next_level", "Next level")]) {
            B.chooseTarget(s, nextLevel: $0 == "next_level")
        }]
        if next {
            let picked = target["kinds"] is [Any] ? Doc.words(target["kinds"]) : ["sr", "period", "session", "swing"]
            second += [tf("At least (R away)", "min_r", 1, 20), tf("Short of the level by (ATR)", "buffer_atr", 0.1, 5),
                       tf("When no level qualifies (R)", "fallback_r", 0, 20, note: "0 skips the trade; more places the target this many times the risk instead."),
                       .many("target.kinds", "Levels the target may stop short of", picked, B.structureLevels) { B.setTarget(s, "kinds", $0) }]
        } else {
            let aim = B.ownAim(s)
            second.append(.number("target.r", aim.map { "Target (times the risk, 0 = \($0))" } ?? "Target (times the risk)", B.targetR(s), max: 20) { B.setTargetR(s, $0) })
        }
        return [FieldGroup("stop", "Stop", first), FieldGroup("target", "Target", note: B.atStructure(s) ? B.structureNote : nil, second)]
    }

    // MARK: - exits

    private static func exits(_ s: JSONDoc) -> [FieldGroup] {
        let e = B.exits(s)
        func f(_ label: String, _ key: String, _ high: Double? = nil, low: Double = 0, whole: Bool = false) -> DocField {
            .number("exit." + key, label, Doc.num(e[key]), min: low, max: high, whole: whole) { B.setExitField(s, key, $0) }
        }
        var out: [FieldGroup] = [FieldGroup("about", "Its own exits", note: B.exitsNote, [])]
        for part in B.ExitPart.allCases {
            let on = B.exitOn(s, part)
            var fields: [DocField] = [.on("exit." + part.rawValue, part.title, on, note: part.line) { B.setExit(s, part, on: $0) }]
            var group: FieldGroup
            if on {
                switch part {
                case .breakeven: fields += [f("At (R in profit)", "breakeven_r", 20), f("Lock in (R beyond the entry)", "lock_r")]
                case .trail: fields += [f("After (R in profit)", "trail_after_r", 20), f("Distance behind price (ATR)", "trail_atr", 20)]
                case .level: fields += [f("Only levels at least (R from the entry)", "level_min_r", 20), f("Short of the level by (ATR)", "level_buffer_atr", 5)]
                case .candles: fields.append(f("Behind the last (candles)", "trail_bars", 250, low: 2, whole: true))
                case .average: fields.append(f("Average of the last (candles)", "close_past_average", 250, low: 2, whole: true))
                case .after: fields.append(f("Close after (candles)", "exit_after_bars", 250, low: 1, whole: true))
                case .pyramid: fields += pyramid(s, Doc.obj(e["pyramid"]))
                case .partials:
                    for (i, p) in B.partials(s).enumerated() {
                        fields.append(.number("partial\(i).at", "Step \(i + 1): at (R in profit)", Doc.num(p["at_r"]), max: 20) { B.setPartial(s, i, "at_r", $0) })
                        fields.append(.number("partial\(i).close", "Step \(i + 1): close (% of the trade)", Doc.num(p["close_pct"]), max: 100) { B.setPartial(s, i, "close_pct", $0) })
                    }
                }
            }
            group = FieldGroup("exit." + part.rawValue, part.title, fields)
            if on, part == .partials {
                let steps = B.partials(s)
                if steps.count < B.maxPartials { group.add = ("Add a step", B.addPartial(s)) }
                if steps.count > 1 { group.remove = ("Remove the last step", B.removePartial(s, steps.count - 1)) }
            }
            out.append(group)
        }
        return out
    }

    private static func pyramid(_ s: JSONDoc, _ p: JSONDoc) -> [DocField] {
        let locks = Doc.has(p, "lock_r")
        return [
            .number("pyramid.step", "Every (R)", Doc.num(p["step_r"], 1), max: 20) { B.setPyramid(s, "step_r", $0) },
            .number("pyramid.adds", "Up to (adds)", Doc.num(p["max_adds"], 2), min: 1, max: 10, whole: true) { B.setPyramid(s, "max_adds", $0) },
            .on("pyramid.lock", "Lock profit on every add", locks) { B.setPyramid(s, "lock_r", $0 ? 0 as Any : NSNull() as Any) },
            locks ? .number("pyramid.keep", "Keep at least (R, 0 = break-even)", Doc.num(p["lock_r"]), max: 10) { B.setPyramid(s, "lock_r", $0) }
                : .on("pyramid.protected", "Only after break-even", !Doc.isFalse(p["require_protected"])) { B.setPyramid(s, "require_protected", $0) },
        ]
    }

    // MARK: - session and risk

    private static func session(_ s: JSONDoc) -> [FieldGroup] {
        let session = Doc.obj(s["session"])
        let days = session["days"] is [Any] ? RawJSON.list(session["days"]).map { RawJSON.bool($0) == true } : [true, true, true, true, true, false, false]
        func put(_ key: String, _ value: Any) -> JSONDoc { Doc.with(s, "session", Doc.with(session, key, value)) }
        func n(_ label: String, _ key: String, _ high: Double? = nil, low: Double = 0, whole: Bool = false) -> DocField {
            .number(key, label, Doc.num(s[key]), min: low, max: high, whole: whole) { Doc.with(s, key, $0) }
        }
        let picked = B.days.enumerated().filter { $0.offset < days.count && days[$0.offset] }.map(\.element)
        var hours: [DocField] = [
            .number("start", "Session start (broker minute)", Doc.num(session["start_minute"]), max: 1440, whole: true, note: B.clock(Doc.num(session["start_minute"]))) { put("start_minute", $0) },
            .number("end", "Session end (broker minute)", Doc.num(session["end_minute"]), max: 1440, whole: true, note: B.clock(Doc.num(session["end_minute"]))) { put("end_minute", $0) },
            .many("days", "Days", picked, B.days.map { ($0, $0) }) { now in put("days", B.days.map { now.contains($0) }) },
        ]
        if session["uk_hours"] is [Any] {
            hours.append(.on("uk", "Trade only the hours kept from a test", true, note: "Turn this off to use the session start and end instead.") { on in
                on ? s : Doc.with(s, "session", Doc.without(session, "uk_hours"))
            })
        }
        let changed = B.guardsChanged(s)
        return [
            FieldGroup("hours", "Hours", note: "The same start and end minute means all day.", hours),
            FieldGroup("risk", "Risk and limits", [
                n("Risk percent", "risk_pct", 100), n("Most trades open at once", "max_positions", low: 1, whole: true),
                n("Candles to wait after a trade", "cooldown_bars", whole: true), n("Stop for the day after losing (0 = no limit)", "daily_loss_stop"),
            ]),
            FieldGroup("guards", "More options\(changed > 0 ? " \u{00B7} \(changed) changed" : "")", folded: true, [
                .on("rollover_guard", "Skip the daily rollover", Doc.isTrue(s["rollover_guard"]), note: B.rolloverLine) { B.setGuard(s, "rollover_guard", $0) },
            ] + B.guardFields.map { f in
                .number(f.key, f.label, Doc.num(s[f.key]), max: f.high, whole: f.whole, note: f.line) { B.setGuard(s, f.key, $0) }
            }),
            FieldGroup("management", "Trade management", [
                .choice("management", "Who manages its trades", Doc.str(s["management"]) == "account" ? "account" : "own",
                        [("own", "This strategy\u{2019}s own"), ("account", "The account\u{2019}s")],
                        note: "The account\u{2019}s uses your Trade management settings once a trade is open.") {
                    $0 == "account" ? Doc.with(s, "management", "account") : Doc.without(s, "management")
                },
            ]),
        ]
    }
}
