import XCTest
@testable import DeskKit

final class DeviceSafetyTests: XCTestCase {
    func testLeaseAnswers() {
        func taken(_ s: String) -> LeaseAnswer { .taken(Data(s.utf8)) }
        XCTAssertEqual(taken(#"{"granted":true}"#), .granted)
        XCTAssertEqual(taken(#"{"granted":true,"disarm":true}"#), .disarmAsked)
        XCTAssertEqual(taken(#"{"granted":false,"lease":{"device_name":"Pixel"}}"#), .heldElsewhere("Pixel"))
        XCTAssertEqual(taken("nonsense"), .unknown)
        XCTAssertEqual(LeaseAnswer.held(Data(#"{"lease":null}"#.utf8)), .free)
        XCTAssertNotNil(LeaseAnswer.heldElsewhere("").refusal)
        for a in [LeaseAnswer.granted, .unknown, .noHub, .free] { XCTAssertNil(a.refusal); XCTAssertNil(a.ending(1)) }
        XCTAssertTrue(LeaseAccount(login: 1, server: "Demo ").same(LeaseAccount(login: 1, server: "demo")))
        XCTAssertFalse(LeaseAccount(login: 0, server: "x").known)
    }

    func testSmartAlertsOnDrawings() throws {
        let a = DrawingPoint(time: 1000, price: 10), b = DrawingPoint(time: 2000, price: 12)
        let line = try XCTUnwrap(SmartAlert(drawing: ChartMarking(tool: .trend_line, points: [a, b], id: "x"), symbol: "XAUUSD", timeframe: "M15"))
        XCTAssertEqual(line.id, "draw-x")
        XCTAssertFalse(line.over(now: 1500))
        XCTAssertTrue(line.over(now: 2001))
        let ray = try XCTUnwrap(SmartAlert(drawing: ChartMarking(tool: .ray, points: [a, b], id: "y"), symbol: "XAUUSD", timeframe: "M15"))
        XCTAssertFalse(ray.over(now: 9999))
        XCTAssertEqual(RawJSON.bool(try RawJSON.object(try ray.body(paused: true))["paused"]), true)
        XCTAssertNil(SmartAlert.Fired.parse(Data("{}".utf8)))
    }

    func testTheOfferedStopIsTighterAndNotPastThePrice() {
        let spec = CoreSpec(symbol: "XAUUSD", referencePrice: 2650)
        let p = CorePosition(ticket: 1, symbol: "XAUUSD", side: "buy", volume: 0.03, priceOpen: 2640, sl: 2630)
        let low = MarketTurns.Swing(time: 5, price: 2645, high: false)
        let stop = ProfitWarning.tighter(p, [low], spec, bid: 2650, ask: 2650.2)
        XCTAssertNotNil(stop)
        XCTAssertLessThan(stop ?? 0, 2645)
        XCTAssertGreaterThan(stop ?? 0, 2630)
        XCTAssertNil(ProfitWarning.tighter(p, [low], spec, bid: 2640, ask: 2640.2), "the price has gone past it")
        XCTAssertEqual(ProfitWarning.halved(0.03, spec), 0.01)
        XCTAssertNil(ProfitWarning.halved(0.01, spec))
    }

    func testLiveFlowReports() throws {
        let (body, newest) = LiveFlowRelay.report("BTCUSDm", try RawJSON.object(Data(#"{"live":true,"minutes":[[60000,1,2],[120000,3],[180000,5,6]]}"#.utf8)))
        XCTAssertEqual(newest, 180_000)
        XCTAssertEqual(RawJSON.list(body["minutes"]).count, 2)
        XCTAssertEqual(body["symbol"] as? String, "BTCUSDm")
        XCTAssertEqual(LiveFlowRelay.report("B", [:]).0["reason"] as? String, "stale")
    }

    func testConnectionCheck() {
        XCTAssertEqual(ConnectionCheck.places("a.b:443, [::1]:80,bad,c:0"), [.init(host: "a.b", port: 443), .init(host: "::1", port: 80)])
        var c = ConnectionCheck()
        c.brand = "Brand"; c.signedIn = true; c.hubOK = true
        XCTAssertEqual(c.meaning.count, 1)
        c.broker = [Probe("x", ok: false)]; c.control = Probe("y", ok: true)
        XCTAssertTrue(c.meaning[0].contains("blocking"))
        c.online = false
        XCTAssertTrue(c.meaning[0].contains("no working internet"))
        XCTAssertTrue(c.report.contains("What this means:"))
    }

    func testAppLock() {
        XCTAssertFalse(AppLockRule.locks(away: nil, wait: 0))
        XCTAssertTrue(AppLockRule.locks(away: 0, wait: 0))
        XCTAssertFalse(AppLockRule.locks(away: 59, wait: 60))
        XCTAssertTrue(AppLockRule.locks(away: -5, wait: 900))
    }

    func testSecurityWords() throws {
        XCTAssertEqual(HubSecurity.spaced("ABCDEFGHI"), "ABCD EFGH I")
        XCTAssertTrue(try HubSecurity.parse(Data(#"{"totp":true}"#.utf8)).twoStep)
        let t = AccessToken(id: 1, name: "a", scopes: [], ends: 86_400_000, used: 0)
        XCTAssertEqual(t.words(TimeZone(secondsFromGMT: 0)!), "Read only. Ends 2 Jan 1970. Not used yet.")
        XCTAssertTrue(OwnComputer(id: 1, name: "PC", online: false, tools: []).words.hasPrefix("Not connected"))
    }
}
