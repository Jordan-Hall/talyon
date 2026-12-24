import XCTest
@testable import DeskKit

final class JournalTests: XCTestCase {
    private func trade(_ id: Int64, close: Int64, net: Double, comment: String = "") -> ClosedTrade {
        ClosedTrade(positionId: id, symbol: "XAUUSD", side: "buy", openTime: close - 600, closeTime: close, entry: 100, exit: 101, volume: 0.1,
                    profit: net, swap: 0, commission: 0, closeReason: "", openComment: comment)
    }
    private func entry(_ id: Int64, source: String = "trade", ticket: String = "7", closed: Int64 = 1_000_000, extra: String = "") throws -> JournalEntry {
        let text = #"{"id":"\#(id)","source":"\#(source)","account":"5","ticket":"\#(ticket)","symbol":"XAUUSD","side":"buy","lots":0.1,"open_price":100,"close_price":101,"opened_ms":400000,"closed_ms":\#(closed),"profit":9\#(extra)}"#
        return try XCTUnwrap(JournalEntry(try RawJSON.object(Data(text.utf8))))
    }

    func testNoTradeIsListedTwice() throws {
        let rows = TradeLedger.merge([trade(7, close: 1000, net: 10)], login: 5, entries: [try entry(1), try entry(1), try entry(2, ticket: "8"), try entry(3, source: "manual")],
                                     fromMs: 0, toMs: 2_000_000)
        XCTAssertEqual(rows.map(\.id).sorted(), ["h:2", "h:3", "t:7"])
        XCTAssertEqual(rows.first { $0.id == "t:7" }?.entry?.id, 1)
        XCTAssertFalse(try XCTUnwrap(rows.first { $0.id == "h:3" }).onAccount)
        XCTAssertEqual(TradeLedger.counts(rows), "3 trades, 3 won, 0 lost")
    }

    func testBalancesWalkBackAndTheShareNeedsTheAccountsOwnTrades() throws {
        let rows = TradeLedger.merge([trade(1, close: 100, net: 10), trade(2, close: 200, net: -5)], login: 5, entries: [], fromMs: 0, toMs: 1_000_000)
        XCTAssertEqual(rows.map(\.trade.positionId), [2, 1])
        XCTAssertEqual(TradeLedger.balances(rows, balance: 105, login: 5), ["t:2": 105, "t:1": 110])
        XCTAssertEqual(try XCTUnwrap(TradeLedger.percent(rows, all: rows, balance: 105, equity: 0, floating: 0, login: 5)), 5, accuracy: 1e-9)
        let byHand = LedgerRow(kind: .logged, trade: trade(0, close: 1, net: 1), entry: nil)
        XCTAssertNil(TradeLedger.percent([byHand], all: rows, balance: 105, equity: 0, floating: 0, login: 5))
    }

    func testTheFileCannotRunAComment() {
        let csv = TradeLedger.csv([LedgerRow(kind: .account, trade: trade(1, close: 100, net: 1), entry: nil)], offsetSeconds: 0) { _ in "=1+1" }
        XCTAssertTrue(csv.contains("\"'=1+1\""))
    }

    func testTypedTrade() throws {
        var t = TypedTrade(now: Date(timeIntervalSince1970: 1000))
        XCTAssertThrowsError(try t.fields().get())
        t.symbol = " xauusd "; t.profit = "-12.5"
        let doc = try t.fields().get()
        XCTAssertEqual(doc["symbol"] as? String, "XAUUSD")
        XCTAssertEqual(RawJSON.number(doc["profit"]), -12.5)
        XCTAssertTrue(doc["stop_loss"] is NSNull)
        XCTAssertNil(TypedTrade.new(doc, JournalNotes())["stop_loss"])
        t.closed = Date(timeIntervalSince1970: 0)
        XCTAssertThrowsError(try t.fields().get())
        XCTAssertEqual(JournalNotes.list("Calm, calm, rushed", most: 5), ["Calm", "rushed"])
    }

    func testMoneyInTwoCurrenciesIsNotAdded() {
        let rows = [LedgerRow(kind: .account, trade: trade(1, close: 100, net: 1), entry: nil), LedgerRow(kind: .account, trade: trade(2, close: 100, net: 2), entry: nil)]
        let totals = TradeLedger.totals(rows) { $0.trade.positionId == 1 ? "gbp" : "usd" }
        XCTAssertEqual(totals.map(\.currency), ["GBP", "USD"])
        XCTAssertEqual(totals.map(\.net), [1, 2])
    }

    func testPeriods() {
        let w = HistoryPeriod.week.window(now: 10 * 86_400 + 50, offsetSeconds: 0, from: Date(), to: Date())
        XCTAssertEqual(w.from, 4 * 86_400)
        XCTAssertGreaterThan(w.to, 10 * 86_400 + 50)
    }
}
