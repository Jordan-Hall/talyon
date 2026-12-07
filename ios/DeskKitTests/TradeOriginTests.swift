import XCTest
@testable import DeskKit

/// The Android TradeOriginTest cases, one for one.
final class TradeOriginTests: XCTestCase {
    // Sample channel names with the decorations channel_tag drops.
    private let channels: [ChannelRef] = [
        "TT signals", "SIGNAL FORUM", "Elite Scalping", "Gold Calls",
        "Alpha Desks & Rooms 2:0", "Ox Pulses", "Brisk Trades 2:0", "Pro Signals 2:0",
        "A&Z East Sessions 2:0", "ZQ Band Trader",
    ].enumerated().map { ChannelRef(id: -1000 - Int64($0.offset), name: $0.element) }

    func testTagsMatchTheEngine() {
        XCTAssertEqual(TradeOrigin.channelTag("TT signals"), "TT signals")
        XCTAssertEqual(TradeOrigin.channelTag("Alpha Desks & Rooms 2:0"), "Alpha Desks Rooms")
        XCTAssertEqual(TradeOrigin.channelTag("ZQ Band Trader"), "ZQ Band Trader")
        XCTAssertEqual(TradeOrigin.channelTag("A&Z East Sessions 2:0"), "AZ East Sessions")
        XCTAssertEqual(TradeOrigin.channelTag("Pro Signals 2:0"), "Pro Signals 20")
    }

    func testNoTwoChannelsShareATag() {
        let tags = channels.map { TradeOrigin.channelTag($0.name).lowercased() }
        for (i, a) in tags.enumerated() {
            XCTAssertGreaterThanOrEqual(a.filter { $0.isLetter || $0.isNumber }.count, 4, a)
            for (j, b) in tags.enumerated() where i != j {
                XCTAssertFalse(a.hasPrefix(b) || b.hasPrefix(a), "\(a) vs \(b)")
            }
        }
    }

    func testAChannelTaggedCommentIsASignal() {
        XCTAssertEqual(TradeOrigin.sourceOf("Alpha Desks Rooms 4203", channels: channels), .signals)
        XCTAssertEqual(TradeOrigin.channelOf("Alpha Desks Rooms 4203#8f2a", channels: channels)?.name, "Alpha Desks & Rooms 2:0")
        XCTAssertEqual(TradeOrigin.channelOf("TT signals 77", channels: channels)?.name, "TT signals")
        XCTAssertEqual(TradeOrigin.channelOf("Pro Signals 20 1234", channels: channels)?.name, "Pro Signals 2:0")
        XCTAssertEqual(TradeOrigin.channelOf("SIGNAL FORUM 981", channels: channels)?.name, "SIGNAL FORUM")
    }

    func testACommentTheBrokerCutShortStillFindsItsChannel() {
        // MT5 keeps what fits and appends "#…": the message number is gone.
        XCTAssertEqual(TradeOrigin.channelOf("Alpha Desks Roo#f8bcea04", channels: channels)?.name, "Alpha Desks & Rooms 2:0")
        XCTAssertEqual(TradeOrigin.sourceOf("Alpha Desks Roo#f8bcea04", channels: channels), .signals)
    }

    func testABasketIdCommentFindsItsChannel() {
        XCTAssertEqual(TradeOrigin.channelOf("bkt-1000-3", channels: channels)?.name, "TT signals")
    }

    func testUnknownCommentsAreNotSignals() {
        for c in ["[sl 2350.10]", "EA_Grid v2", "Scalper #3", "provider", "hedge", "SomeEA", "EA 12345", "Grid 12 x", "layer:10:1"] {
            XCTAssertEqual(TradeOrigin.sourceOf(c, channels: channels), .other, c)
            XCTAssertNil(TradeOrigin.channelOf(c, channels: channels), c)
            XCTAssertFalse(TradeOrigin.signalShaped(c), c)
        }
    }

    func testADeletedChannelsTradesShowAsTelegram() {
        let without = channels.filter { !$0.name.contains("Alpha Desks") }
        XCTAssertEqual(TradeOrigin.sourceOf("Alpha Desks Rooms 4203", channels: without), .signals)
        XCTAssertEqual(TradeOrigin.channelOf("Alpha Desks Rooms 4203", channels: without), ChannelRef(id: 0, name: TradeOrigin.telegram))
    }

    func testASignalShapedCommentWithNoKnownChannelIsATelegramSignal() {
        // Trades opened from a channel that has since gone still show.
        XCTAssertEqual(TradeOrigin.sourceOf("Old Channel Name 4020#4", channels: []), .signals)
        XCTAssertEqual(TradeOrigin.channelOf("Old Channel Name 4020#4", channels: []), ChannelRef(id: 0, name: "Telegram"))
        XCTAssertEqual(TradeOrigin.sourceOf("bkt-1009999999999-12-leg0", channels: []), .signals)
        XCTAssertEqual(TradeOrigin.channelOf("bkt-1009999999999-12-leg0", channels: []), ChannelRef(id: 1_009_999_999_999, name: "Telegram"))
        // Strategy, by-hand and other comments are unchanged.
        XCTAssertEqual(TradeOrigin.sourceOf("AUTO h1", channels: []), .auto)
        XCTAssertEqual(TradeOrigin.sourceOf("mobile", channels: []), .manual)
        XCTAssertEqual(TradeOrigin.sourceOf("", channels: []), .manual)
        XCTAssertEqual(TradeOrigin.sourceOf("SomeEA", channels: []), .other)
        for c in ["AUTO 123", "mobile 5", "manual 12", "re-4411", "st:det1 5"] {
            XCTAssertNil(TradeOrigin.channelOf(c, channels: []), c)
            XCTAssertFalse(TradeOrigin.signalShaped(c), c)
        }
    }

    func testManualAndAutoAreRecognised() {
        for c in ["", "mobile", "mobile:5d1c", "manual", "oneclick#12", "re-4411"] {
            XCTAssertEqual(TradeOrigin.sourceOf(c, channels: channels), .manual, c)
        }
        for c in ["AUTO m15_breakout_v1", "st:breakout", "st:det1#abcdefgh"] {
            XCTAssertEqual(TradeOrigin.sourceOf(c, channels: channels), .auto, c)
        }
    }
}
