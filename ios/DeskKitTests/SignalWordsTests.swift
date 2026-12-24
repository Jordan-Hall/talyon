import XCTest
@testable import DeskKit

/// The Android SignalWordsTest cases, plus the channel rules in words and the
/// settings edit that changes a channel's mode.
final class SignalWordsTests: XCTestCase {
    func testEngineReasonsBecomeSentences() {
        // The strings gd-core records: Debug of inbox::Ignored, plus its literals.
        XCTAssertEqual(SignalWords.reason("NotASignal"), "No trade in this message: chat, results or commentary.")
        XCTAssertEqual(SignalWords.reason("Refused(\"the stop is on the wrong side of the entry\")"),
                       "Refused: the stop is on the wrong side of the entry.")
        XCTAssertEqual(SignalWords.reason("duplicate_of_open_basket"), "The same call as a trade already open, so it was not placed twice.")
        XCTAssertTrue(SignalWords.reason("prior_delivery_uncertain; no automatic replay").contains("Check MT5"))
        XCTAssertTrue(SignalWords.reason("TooManyOpen").contains("as many trades open"))
        XCTAssertEqual(SignalWords.reason("something_new"), "Something new")
        XCTAssertEqual(SignalWords.reason(""), "")
    }

    func testEveryOutcomeCarriesAMarkAsWellAsAWord() {
        for o in ["placed", "managed", "queued", "failed", "withdrawn", "ignored", "uncertain"] {
            let s = SignalWords.outcome(o)
            let first = s.unicodeScalars.first!
            XCTAssertFalse(CharacterSet.alphanumerics.contains(first), s)
            XCTAssertTrue(s.contains(" "), s)
        }
    }

    func testAnOfferSaysWhenTheStopIsTheDesksOwn() throws {
        let json = """
        {"channel": "TT signals", "plan": {"symbol": "XAUUSD", "side": "sell", "legs": [{"entry": 0.0, "volume": 0.02}],
         "stop": 2370.0, "targets": [2355.0, 2350.0], "stop_assumed": true, "risk_cash": 5.2}}
        """
        let p = try DeskClient.decode(CorePending.self, Data(json.utf8))
        let offer = SignalWords.offer(p)
        XCTAssertEqual(offer.head, "Sell Gold at market")
        XCTAssertEqual(offer.detail, "Stop 2370.00 (the channel gave none; this is Talyon's own) · TP1 2355.00, TP2 2350.00 · risks 5.20 if stopped")
    }

    func testTheChannelsPlanIsSaidInWords() {
        let plan = [TakeProfitStep(target: 1, closePct: 50, stopAfter: "breakeven"),
                    TakeProfitStep(target: 2, closePct: 30, stopAfter: "previous_target"),
                    TakeProfitStep(target: 3, closePct: 0, stopAfter: "keep")]
        let c = SignalChannel(id: 1, name: "TT signals", takeProfitPlan: plan, exit: ChannelExit(brokerTarget: 3))
        // The Android TradeViewTest planAt cases.
        XCTAssertEqual(c.planAt(1), "close 50%, stop to breakeven")
        XCTAssertEqual(c.planAt(2), "close 30%, stop to TP1")
        XCTAssertNil(c.planAt(3))
        XCTAssertEqual(c.rulesSummary, "50% at TP1, 30% at TP2, rest runs to TP4; stop to breakeven after TP1, stop to TP1 after TP2")
        XCTAssertEqual(SignalChannel(id: 2, name: "x").rulesSummary, "No plan: all of it closes at TP2")
        XCTAssertEqual(SignalChannel(id: 3, name: "y", exit: ChannelExit(brokerTarget: 0)).rulesSummary, "No plan: it all runs on the stop")
        XCTAssertEqual(SignalChannel.percent(12.5), "12.5")
    }
}

final class SettingsJSONTests: XCTestCase {
    private let settings = """
    {"max_stale_ms": 5000, "symbols": ["XAUUSD"], "auto_cull": {"enabled": true, "min_trades": 20},
     "signal_channels": [
       {"id": -1001234567890, "name": "Omegas Pulses", "mode": "auto", "risk_pct": 0.5,
        "take_profit_plan": [{"target": 1, "close_pct": 50.0, "stop_after": "breakeven"}],
        "exit": {"broker_target": 3, "stagger_targets": false}, "dialect": {}},
       {"id": -1009876543210, "name": "Gold VIP", "mode": "notify", "note": null}
     ]}
    """

    private func object(_ data: Data) throws -> NSDictionary {
        try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? NSDictionary)
    }

    func testOnlyTheChosenChannelsModeChanges() throws {
        let before = Data(settings.utf8)
        let after = try SettingsJSON.settingChannelMode(before, channelId: -1_009_876_543_210, mode: .auto)
        let edited = try object(after)
        // Everything else, on this channel and everywhere, arrives as it was.
        let expected = try XCTUnwrap(JSONSerialization.jsonObject(with: before) as? [String: Any])
        var channels = try XCTUnwrap(expected["signal_channels"] as? [[String: Any]])
        channels[1]["mode"] = "auto"
        var whole = expected
        whole["signal_channels"] = channels
        XCTAssertEqual(edited, whole as NSDictionary)
        let firstChannel = try XCTUnwrap((edited["signal_channels"] as? [NSDictionary])?.first)
        XCTAssertEqual(firstChannel["mode"] as? String, "auto")
        XCTAssertNotNil(firstChannel["take_profit_plan"], "another channel's rules survive")
    }

    func testAskMeIsWrittenAsTheEnginesWord() throws {
        let after = try SettingsJSON.settingChannelMode(Data(settings.utf8), channelId: -1_001_234_567_890, mode: .askMe)
        let channels = try XCTUnwrap(try object(after)["signal_channels"] as? [NSDictionary])
        XCTAssertEqual(channels[0]["mode"] as? String, "notify")
    }

    func testAnUnknownChannelChangesNothing() {
        XCTAssertThrowsError(try SettingsJSON.settingChannelMode(Data(settings.utf8), channelId: 42, mode: .off))
        XCTAssertThrowsError(try SettingsJSON.settingChannelMode(Data("[]".utf8), channelId: 42, mode: .off))
    }
}
