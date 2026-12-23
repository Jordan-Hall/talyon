import XCTest
@testable import DeskKit

final class DeskExtrasTests: XCTestCase {
    private func trade(_ ticket: Int64, _ side: String = "buy", _ symbol: String = "XAUUSD", lots: Double = 0.2, entry: Double = 2000, sl: Double = 0, tp: Double = 0) -> CorePosition {
        var p = CorePosition(); p.ticket = ticket; p.side = side; p.symbol = symbol; p.volume = lots; p.priceOpen = entry; p.sl = sl; p.tp = tp
        return p
    }
    private func order(_ ticket: Int64, _ kind: String = "buy_limit", price: Double = 1990) -> CoreOrder {
        CoreOrder(ticket: ticket, symbol: "XAUUSD", kind: kind, volume: 0.1, price: price)
    }
    private func json(_ text: String) -> Data { Data(text.utf8) }

    // MARK: - merged trades

    func testOnlyTheMergedTicketsStillOpenMakeAGroup() {
        var s = CoreState()
        s.positions = [trade(1, lots: 0.1, entry: 2000), trade(2, lots: 0.3, entry: 2004), trade(3), trade(4, "sell")]
        s.orders = [order(5)]
        s.tradeGroups = [[1, 2, 5, 9], [3, 4]]
        let groups = MergedTrade.list(s)
        XCTAssertEqual(groups.count, 1, "a buy and a sell are never one trade")
        XCTAssertEqual(groups[0].tickets, [1, 2, 5])
        XCTAssertEqual(groups[0].averageEntry ?? 0, 2003, accuracy: 1e-9)
        XCTAssertEqual(groups[0].sizeWords, "0.4 lots in 2 trades, 1 waiting")
    }

    func testALevelIsShownForAllOnlyWhenAllHaveIt() {
        let same = MergedTrade(symbol: "XAUUSD", buy: true, trades: [ManagedTrade(position: trade(1, sl: 1990)), ManagedTrade(position: trade(2, sl: 1990))])
        XCTAssertEqual(same.shared({ $0.tp }, digits: 2), "None")
        XCTAssertNotEqual(same.shared({ $0.sl }, digits: 2), "Differ")
        let two = MergedTrade(symbol: "XAUUSD", buy: true, trades: [ManagedTrade(position: trade(1, sl: 1990)), ManagedTrade(position: trade(2))])
        XCTAssertEqual(two.shared({ $0.sl }, digits: 2), "Differ")
    }

    func testAnEmptyLevelIsLeftAsEachTradeHasIt() {
        let t = ManagedTrade(position: trade(1, sl: 1990))
        XCTAssertEqual(GroupAction.levels(stop: nil, target: 2020).operation(t, spec: nil), .edit(sl: 1990, tp: 2020, entry: nil))
        XCTAssertNil(GroupAction.levels(stop: nil, target: nil).operation(t, spec: nil))
        let bare = ManagedTrade(position: trade(2))
        XCTAssertEqual(GroupAction.levels(stop: nil, target: 2020).operation(bare, spec: nil), .edit(sl: 0, tp: 2020, entry: nil), "no stop is made up")
    }

    func testAWaitingOrderIsCancelledAndNotHalved() {
        let o = ManagedTrade(order: order(5))
        XCTAssertEqual(GroupAction.close.operation(o, spec: nil), .cancel)
        XCTAssertNil(GroupAction.half.operation(o, spec: CoreSpec()))
        XCTAssertNil(GroupAction.breakeven.operation(o, spec: nil))
    }

    func testHalfKeepsToTheBrokersSteps() {
        XCTAssertEqual(GroupAction.part(0.05, percent: 50, min: 0.01, step: 0.01) ?? 0, 0.02, accuracy: 1e-9)
        XCTAssertNil(GroupAction.part(0.01, percent: 50, min: 0.01, step: 0.01))
        XCTAssertNil(GroupAction.part(1, percent: 50, min: 0.01, step: 0))
    }

    func testMergingBringsTheRestOfAGroup() {
        let a = ManagedTrade(position: trade(1)), b = ManagedTrade(position: trade(2)), c = ManagedTrade(position: trade(3))
        XCTAssertEqual(MergedTrade.tickets([a, c], groups: [MergedTrade(symbol: "XAUUSD", buy: true, trades: [a, b])]), [1, 2, 3])
        XCTAssertNotNil(MergedTrade.problem([a]))
        XCTAssertNil(MergedTrade.problem([a, c]))
        XCTAssertNotNil(MergedTrade.problem([a, ManagedTrade(position: trade(4, "sell"))]))
    }

    func testALostAnswerIsNotCalledARefusal() {
        var r = GroupResult(); r.done = 1; r.unsure = 7
        XCTAssertEqual(r.words(of: 3), "1 of 3 confirmed by the broker. Trade 7 is not confirmed yet, so the rest were not sent. Check your trades before trying again.")
    }

    // MARK: - guards on a waiting order

    func testAGuardIsOnTheRightSideAndNotAlreadyReached() {
        let buy = ManagedTrade(order: order(5)), sell = ManagedTrade(order: order(6, "sell_limit", price: 2010))
        XCTAssertNotNil(OrderGuard.problem(buy, price: nil, untilMs: nil, nowMs: 0, bid: 2000, ask: 2001))
        XCTAssertNil(OrderGuard.problem(buy, price: 2010, untilMs: nil, nowMs: 0, bid: 2000, ask: 2001))
        XCTAssertNotNil(OrderGuard.problem(buy, price: 1999, untilMs: nil, nowMs: 0, bid: 2000, ask: 2001), "already there")
        XCTAssertNotNil(OrderGuard.problem(buy, price: 1980, untilMs: nil, nowMs: 0, bid: 2000, ask: 2001))
        XCTAssertNil(OrderGuard.problem(sell, price: 1995, untilMs: nil, nowMs: 0, bid: 2000, ask: 2001))
        XCTAssertNil(OrderGuard.problem(sell, price: nil, untilMs: 3_600_000, nowMs: 0, bid: nil, ask: nil))
    }

    func testAGuardsTimeMustStillBeAhead() {
        let o = ManagedTrade(order: order(5))
        XCTAssertNotNil(OrderGuard.problem(o, price: nil, untilMs: 5_000_000, nowMs: 6_000_000, bid: nil, ask: nil))
        XCTAssertNotNil(OrderGuard.problem(o, price: 2010, untilMs: 6_000_000, nowMs: 6_000_000, bid: 2000, ask: 2001))
    }

    func testAGuardSendsOnlyWhatWasSet() throws {
        let d = try RawJSON.object(try OrderGuard.body(ManagedTrade(order: order(5)), price: nil, untilMs: 9))
        XCTAssertEqual(d["side"] as? String, "buy")
        XCTAssertNil(d["invalidate_at"])
        XCTAssertEqual(RawJSON.number(d["expire_at_ms"]), 9)
    }

    // MARK: - strategies

    func testAWatchedStrategyReads() throws {
        let rows = try WatchedStrategy.list(json(#"[{"id":"a","name":"Dip","symbol":"XAUUSD","mode":"alert","state":"setup","nearness":1.4,"line":"Ready","alert_id":"st:a"},{"id":"b","state":"off"}]"#))
        XCTAssertEqual(rows[0].alert, "st:a")
        XCTAssertEqual(rows[0].nearness, 1)
        XCTAssertEqual(rows[1].stateWords, "Off")
        XCTAssertNil(rows[1].alert)
    }

    func testTheSmallAccountOverrideSaysWhatItIsDoing() throws {
        let all = LowAccountOverrides(try RawJSON.object(json(#"{"account":{"login":5,"server":"S","currency":"GBP"},"strategies":[{"id":"a","name":"Dip","strategy_enabled":true,"enabled":true,"eligible":true,"threshold_cash":500,"currency":"GBP"}]}"#)))
        XCTAssertTrue(all.isFor(MobileAccount(login: 5, server: "S", currency: "GBP")))
        XCTAssertFalse(all.isFor(MobileAccount(login: 6, server: "S", currency: "GBP")))
        XCTAssertTrue(all.rows[0].status(account: "GBP").hasPrefix("Active"))
        XCTAssertTrue(all.rows[0].status(account: "USD").contains("does not match"))
        let body = try RawJSON.object(try LowAccountOverrides.body(MobileAccount(login: 5, server: "S", currency: "GBP"), all.rows[0], on: false))
        XCTAssertEqual(RawJSON.bool(body["expected_enabled"]), true)
        XCTAssertEqual(RawJSON.bool(body["acknowledge"]), false)
    }

    // MARK: - channels

    func testAChannelIsOnlyMentionedWhenSomethingIsUp() throws {
        let rows = try ChannelStanding.list(json(#"{"channels":[{"id":1,"configured_mode":"auto","effective_mode":"auto"},{"id":2,"configured_mode":"auto","effective_mode":"notify","held":true,"hold_suggested":true,"hold_approved":true},{"id":3,"configured_mode":"auto","effective_mode":"auto","hold_suggested":true,"reason":"Lost 12 of 20."}]}"#))
        XCTAssertNil(rows[0].words)
        XCTAssertTrue(rows[1].words?.contains("works as Ask me") ?? false)
        XCTAssertFalse(rows[1].canHold)
        XCTAssertTrue(rows[2].canHold)
        XCTAssertTrue(rows[2].canKeep)
        let off = try ChannelStanding.list(json(#"{"ask_first":false,"channels":[{"id":4,"configured_mode":"off","effective_mode":"off","hold_suggested":true},{"id":5,"configured_mode":"auto","effective_mode":"notify","held":true,"hold_suggested":true}]}"#))
        XCTAssertNil(off[0].words, "it is not on Auto")
        XCTAssertFalse(off[1].canKeep, "the engine would ignore it")
    }

    func testCopyStopWordsAndChecks() throws {
        var stop = CopyStop()
        XCTAssertNil(stop.problem)
        stop.on = true
        XCTAssertNotNil(stop.problem)
        stop.amount = 120
        XCTAssertNil(stop.problem)
        stop.percent = true
        XCTAssertNotNil(stop.problem)
        let rows = try CopyStopStatus.list(json(#"{"channels":[{"channel_id":3,"name":"A","copy_stop":{"enabled":true,"amount":120,"unit":"money","close_trades":false},"currency":"GBP","since_ms":0,"limit":120,"total":-125,"paused_at_ms":86400000,"paused_loss":125}]}"#))
        XCTAssertEqual(rows[0].pausedWords(TimeZone(secondsFromGMT: 0)!), "Copying stopped: this channel lost 125.00 GBP since 1 Jan.")
        XCTAssertNil(rows[0].progress())
        XCTAssertTrue(rows[0].stop.summary("GBP").contains("120.00 GBP"))
    }

    // MARK: - insights

    func testInsightsLeaveOutEmptyCells() throws {
        let map = ResultMap(try RawJSON.object(json(#"{"heatmap":{"by_session":[{"key":"London","trades":4,"wins":3,"win_rate_pct":75,"net_pnl":10},{"key":"Asia","trades":0}],"losing_utc_hours":[3,14]}}"#)))
        XCTAssertEqual(map.sessions.map(\.id), ["London"])
        XCTAssertEqual(map.sessions[0].words, "4 trades, 75% won")
        XCTAssertEqual(map.losingWords, "Hours that lost money (UTC): 03:00, 14:00.")
        XCTAssertTrue(ScanCell(["bias": "bearish"]).lean.hasPrefix("\u{25BC}"))
        XCTAssertTrue(ScanCell(["bias": "neutral"]).lean.hasSuffix("Flat"))
    }

    // MARK: - rule questions

    func testTheEnginesQuestionsAreReadAndNeverMadeUp() {
        guard case let .pick(_, key, options, other) = RuleQuestion.parse(json(#"{"step":"ask_kind","question":"Which?","options":[{"metric":"losses_day","label":"Losses in a day","group":"Day","likely":true}],"other_label":""}"#)) else { return XCTFail("a choice") }
        XCTAssertEqual(key, "metric")
        XCTAssertEqual(options.first?.value as? String, "losses_day")
        XCTAssertEqual(other, "Something else")
        guard case .refuse = RuleQuestion.parse(json(#"{"step":"new_thing"}"#)) else { return XCTFail("unknown steps refuse") }
        guard case .refuse = RuleQuestion.parse(json(#"{"step":"confirm","rule":{},"read_back":""}"#)) else { return XCTFail("nothing to confirm") }
        guard case let .confirm(_, words) = RuleQuestion.parse(json(#"{"step":"confirm","rule":{"metric":"x"},"read_back":"Stop at 3."}"#)) else { return XCTFail("a rule") }
        XCTAssertEqual(words, "Stop at 3.")
    }

    func testTypedAnswers() {
        XCTAssertNil(RuleQuestion.problem("1.5%", min: 0.1, max: 10))
        XCTAssertNotNil(RuleQuestion.problem("lots", min: 0.1, max: 10))
        XCTAssertNotNil(RuleQuestion.problem("50", min: 0.1, max: 10))
        let w = RuleQuestion.when(days: [5, 1, 2, 3, 4], from: "8am", to: "5pm", zone: "london")
        XCTAssertEqual(w.words, "Weekdays, 8am to 5pm London")
        XCTAssertEqual(Doc.str(Doc.obj(w.answers["hours"])["zone"]), "london")
        XCTAssertNil(RuleQuestion.when(days: [], from: "8am", to: "", zone: "london").answers["hours"])
    }
}

final class TradeAutomationTests: XCTestCase {
    private var buy: ManagedTrade { ManagedTrade(position: CorePosition(ticket: 1, symbol: "XAUUSD", side: "buy", volume: 0.1, priceOpen: 2000)) }

    func testTrailingWritesTheEnginesOwnShape() throws {
        var t = TradeTrail()
        t.way = .atr; t.startInR = true; t.start = 1
        let d = try RawJSON.object(try t.body())
        XCTAssertEqual(Doc.str(Doc.obj(d["start"])["unit"]), "r")
        XCTAssertEqual(Doc.str(Doc.obj(d["mode"])["kind"]), "atr_multiple")
        XCTAssertEqual(RawJSON.number(Doc.obj(d["mode"])["period"]), 14)
        XCTAssertEqual(TradeTrail(d).way, .atr)
        t.numbers["period"] = 2.5
        XCTAssertNotNil(t.problem)
        t.on = false
        XCTAssertNil(t.problem)
    }

    func testATradeWithNoTrailingOfItsOwn() throws {
        XCTAssertNil(TradeTrailStatus(try RawJSON.object(Data(#"{"ticket":1,"override":null,"locked_channel":null}"#.utf8))).own)
        XCTAssertEqual(TradeTrailStatus(try RawJSON.object(Data(#"{"override":{"enabled":false},"locked_channel":"A"}"#.utf8))).own?.on, false)
    }

    func testPartsStayOnTheProfitSideAndLeaveSomethingRunning() {
        var p = PartialPlan()
        XCTAssertNotNil(p.problem(buy, CoreSpec()), "nothing is filled in for the trader")
        p.points = [PartialPlan.Point(price: 1990, percent: 50)]
        XCTAssertNotNil(p.problem(buy, CoreSpec()))
        p.points = [PartialPlan.Point(price: 2010, percent: 50), PartialPlan.Point(price: 2020, percent: 25)]
        XCTAssertNil(p.problem(buy, CoreSpec()))
        p.points.append(PartialPlan.Point(price: 2030, percent: 25))
        XCTAssertNotNil(p.problem(buy, CoreSpec()))
        p.points = [PartialPlan.Point(price: 2010, percent: 2)]
        XCTAssertNotNil(p.problem(buy, CoreSpec()), "less than the smallest size")
    }

    func testTheReversalGuardNeedsACandleToLookFor() {
        var g = ReversalGuard()
        XCTAssertNil(g.problem)
        g.on = true; g.engulfing = false; g.pinBar = false
        XCTAssertNotNil(g.problem)
    }

    func testScoresSayWhatIsKnown() {
        let s = SourceScore(["label": "Alpha", "symbol": "XAUUSD", "closed": 4, "wins": 1, "net": -5])
        XCTAssertEqual(s.name, "Alpha")
        XCTAssertEqual(s.lines("GBP"), ["4 closed, 25% won"])
    }
}
