import XCTest
@testable import DeskKit

final class CommunityTests: XCTestCase {
    private let hour: Int64 = 3_600_000
    private func event(_ more: JSONDoc = [:]) -> MeetEvent {
        MeetEvent((["id": 7, "title": "Meet", "kind": "in_person", "starts_ms": 10 * hour, "ends_ms": 12 * hour] as JSONDoc).merging(more) { _, new in new })
    }

    func testACallCountsDownAndEnds() {
        let call = LiveCall(["id": 1, "title": "Gold", "starts_ms": 10 * hour, "duration_min": 60])
        XCTAssertEqual(call.words(10 * hour - 3_725_000), "Starts in 01:02:05")
        XCTAssertEqual(call.words(-20 * hour), "Starts in 1 d 6 h")
        XCTAssertEqual(call.phase(10 * hour), .live)
        XCTAssertEqual(call.phase(11 * hour), .ended)
        XCTAssertEqual(LiveCall(["status": "cancelled", "starts_ms": 10 * hour]).words(0), "Cancelled")
    }

    func testOneRightStepForAnEvent() {
        XCTAssertEqual(event(["capacity": 10, "spots_left": 3]).step(0).act, .book)
        XCTAssertEqual(event().step(0).act, .coming)
        let full = event(["capacity": 10, "spots_left": 0, "waiting": 2]).step(0)
        XCTAssertEqual(full.act, .waitlist)
        XCTAssertTrue(full.label.hasSuffix("position 3"))
        XCTAssertEqual(event(["capacity": 10, "my_booking": "waiting", "waiting_position": 1]).step(0).act, .leave)
        for closed in [event(["status": "cancelled"]), event(["locked": true]), event(["booking_open": false])] { XCTAssertNil(closed.step(0).act) }
        XCTAssertNil(event().step(12 * hour).act, "it is over")
    }

    func testAJoinLinkOnlyWithAPlaceAndOnlyHttps() {
        XCTAssertNil(event(["kind": "online", "join_url": "https://meet.example/x"]).step(0).join)
        XCTAssertNotNil(event(["kind": "online", "join_url": "https://meet.example/x", "my_booking": "booked"]).step(0).join)
        XCTAssertNil(event(["kind": "online", "join_url": "http://meet.example/x", "my_booking": "booked"]).step(0).join)
    }

    func testPlacesAndRefusalsInWords() {
        XCTAssertEqual(event(["going": 12]).placesWords, "12 going")
        XCTAssertEqual(event(["going": 12, "capacity": 13, "spots_left": 1]).placesWords, "12 going \u{00B7} 1 place left")
        XCTAssertEqual(event(["going": 12, "capacity": 12, "spots_left": 0]).placesWords, "12 going \u{00B7} full")
        XCTAssertEqual(MeetEvent.refusal(HubError(status: 403, message: "event is full")), "This event is full. Every place has been taken.")
        XCTAssertNil(MeetEvent.refusal(HubError(status: 500, message: "boom")))
        XCTAssertNil(event(["location": "Room 1", "locked": true]).map)
        XCTAssertNotNil(event(["location": "Room 1"]).map)
    }

    func testTheCalendarStartsOnMonday() throws {
        let c = EventCalendar(zone: try XCTUnwrap(TimeZone(identifier: "UTC")))
        let dec24 = Date(timeIntervalSince1970: 1_798_070_400) // Thu 24 Dec 2026
        let day = 86_400.0
        XCTAssertEqual(c.weekStart(dec24), dec24.addingTimeInterval(-3 * day))
        let month = c.days(.month, dec24, [])
        XCTAssertEqual(month.count, 35)
        XCTAssertEqual(month.filter(\.inMonth).count, 31)
        XCTAssertEqual(c.days(.week, dec24, []).count, 7)
        let ms = DayWords.ms(dec24)
        let two = MeetEvent(["id": 1, "starts_ms": ms + 20 * hour, "ends_ms": ms + 26 * hour])
        XCTAssertEqual(c.days(.week, dec24, [two]).filter { !$0.events.isEmpty }.count, 2, "it shows on both days")
        XCTAssertEqual(c.days(.list, dec24, [two]).count, 1)
        XCTAssertEqual(c.title(.week, dec24), "21 Dec to 27 Dec")
    }

    func testFiltersKeepWhatWasAskedFor() {
        let list = [event(), event(["id": 8, "kind": "online"]), event(["id": 9, "my_booking": "booked"])]
        var f = EventFilter()
        XCTAssertEqual(f.keep(list).count, 3)
        f.kind = .online
        XCTAssertEqual(f.keep(list).map(\.id), [8])
        f.kind = .all; f.mine = true
        XCTAssertEqual(f.keep(list).map(\.id), [9])
    }

    func testATraderProfileIsSentWithoutEmptySteps() throws {
        var t = Trader(["id": 3, "name": "Sam", "followers": 1, "specialities": ["Gold"], "path": [["kind": "note", "title": "Read this"], ["kind": "link"]]])
        XCTAssertEqual((t.patch["path"] as? [Any])?.count, 1)
        t.follow(true); t.follow(true)
        XCTAssertEqual(t.followers, 2)
        XCTAssertEqual(Trader.splitList("London, A+ , london,,"), ["London", "A+"])
        XCTAssertEqual(CalendarFeed.subscribe(try XCTUnwrap(URL(string: "https://a.example/x")))?.scheme, "webcal")
    }
}

final class CopierTests: XCTestCase {
    func testARuleKeepsWhatIsNotShown() throws {
        let data = Data(#"{"rules":[{"account_id":"501","enabled":true,"scale_mode":{"mode":"lot_multiplier","value":2},"copy_sl_tp":false,"max_slippage_pips":9,"symbol_overrides":{"XAUUSD":"GOLD"},"later":"kept"}]}"#.utf8)
        var rule = try XCTUnwrap(CopyRule.parse(data).first)
        XCTAssertEqual(rule.size, .times)
        XCTAssertEqual(rule.amount, 2)
        XCTAssertEqual(rule.names, ["XAUUSD": "GOLD"])
        XCTAssertEqual(rule.summary, "times the lots: 2, without stops or targets")
        rule.size = .risk
        XCTAssertEqual(rule.json["later"] as? String, "kept")
        XCTAssertEqual((rule.json["scale_mode"] as? JSONDoc)?.count, 1, "this way takes no number")
    }

    func testRulesThatCannotBeSaved() {
        var a = CopyRule(account: "501")
        XCTAssertNil(CopyRule.problem([a]))
        XCTAssertNotNil(CopyRule.problem([a, CopyRule(account: " 501 ")]))
        XCTAssertNotNil(CopyRule.problem([CopyRule(account: " ")]))
        a.size = .fixed; a.amount = 0
        XCTAssertNotNil(CopyRule.problem([a]))
    }

    func testWhatEachAccountWouldGet() throws {
        let plans = try CopyPlan.parse(Data(#"{"plans":[{"account_id":"1","ok":true,"plan":{"side":"sell","volume":0.2,"symbol":"XAUUSD","sl":2650}},{"account_id":"2","ok":false,"reason":"follower disabled"}]}"#.utf8))
        XCTAssertEqual(plans[0].words, "\u{25BC} Sell 0.2 lots of XAUUSD, stop 2650")
        XCTAssertEqual(plans[1].words, "Switched off")
        XCTAssertFalse(plans[1].ok)
    }

    func testRiskIsKnownOnlyWithAStopThatCanLose() {
        let spec = CoreSpec(symbol: "XAUUSD", tickSize: 0.01, tickValue: 1)
        func risk(_ sl: Double) -> Double {
            CopyPlan.master(CorePosition(symbol: "XAUUSD", side: "buy", volume: 0.5, priceOpen: 2000, sl: sl), spec: spec, equity: 1000)["master_risk_cash"] as? Double ?? -1
        }
        XCTAssertEqual(risk(1990), 500, accuracy: 1e-6)
        XCTAssertEqual(risk(0), 0)
        XCTAssertEqual(risk(2010), 0, "a stop in profit risks nothing")
    }
}

final class MonitorTests: XCTestCase {
    private let data = Data(#"{"summary":{"active_leases":2,"mt5_login_errors":1},"accounts":[{"id":1,"user_name":"Sam","login":501,"login_masked":"5••","server":"Demo","session_state":"active","drops_window":3}],"incidents":[{"id":4,"user_id":9,"account":501,"account_masked":"5••","category":"mt5_login_error","message":"no","at_ms":5}]}"#.utf8)

    func testHiddenNumbersStayHidden() throws {
        let shown = try Diagnostics.parse(data, hidden: false), hidden = try Diagnostics.parse(data, hidden: true)
        XCTAssertEqual(shown.accounts[0].login, "501")
        XCTAssertEqual(hidden.accounts[0].login, "5\u{2022}\u{2022}")
        XCTAssertEqual(hidden.events[0].account, "5\u{2022}\u{2022}")
        XCTAssertEqual(shown.events[0].who, "User 9")
        XCTAssertEqual(shown.trading, 2)
        XCTAssertEqual(shown.accounts[0].state, "\u{25B3} 3 dropped connections")
    }

    func testSearch() throws {
        let d = try Diagnostics.parse(data, hidden: false)
        XCTAssertEqual(d.matching("sam").accounts.count, 1)
        XCTAssertEqual(d.matching("sam").events.count, 0)
        XCTAssertEqual(d.matching("login failed").events.count, 1)
        XCTAssertEqual(d.matching("  "), d)
    }

    func testSpeedInWords() {
        XCTAssertEqual(SpeedLine.ms(42.4), "42 ms")
        XCTAssertEqual(SpeedLine.ms(1540), "1.5 s")
    }
}
