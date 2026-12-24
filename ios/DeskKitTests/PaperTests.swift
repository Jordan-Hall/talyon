import XCTest
@testable import DeskKit

final class PaperTests: XCTestCase {
    static let json = #"""
    {"accounts":[{"id":7,"name":"Practice","currency":"USD","starting_balance":10000,"balance":10000,"equity":9998,"floating_pnl":-2,
      "margin_used":110,"free_margin":9888,"margin_level_pct":9000,"peak_equity":10000,"day_start_equity":10000,"daily_dd_pct":0.02,"max_dd_pct":0.02,
      "profit_pct":0,"leverage":100,"daily_dd_limit_pct":0,"max_dd_limit_pct":0,"profit_target_pct":0,"status":"active","unpriced":0,
      "positions":[{"id":1,"account_id":7,"symbol":"EURUSD","side":"buy","volume":0.3,"entry_price":1.1002,"mark_price":1.1,"sl":0,"tp":0,"floating_pnl":-2,"opened_ms":1766399900000,"comment":""}],
      "orders":[{"id":1,"account_id":7,"symbol":"EURUSD","kind":"buy_limit","volume":0.1,"price":1.09,"sl":0,"tp":0,"created_ms":1766399900000}],
      "markets":[{"symbol":"EURUSD","digits":5,"contract_size":100000,"per_unit":100000}],
      "recent_trades":[{"id":3,"account_id":7,"symbol":"EURUSD","side":"buy","volume":0.1,"entry_price":1.1,"exit_price":1.2,"sl":0,"tp":0,"pnl":1000,"r_multiple":0,"reason":"","opened_ms":1766399940000,"closed_ms":1766399970000}],
      "created_ms":1,"updated_ms":1}],
     "symbols":[{"symbol":"EURUSD","contract_size":100000,"bid":1.1,"ask":1.1002,"price":1.1,"spread":0.0002,"source":"live_broker_feed","updated_ms":1}]}
    """#

    static func list() throws -> PaperList { try JSONDecoder().decode(PaperList.self, from: Data(json.utf8)) }

    func testItReadsAsAnAccountLikeAnyOther() throws {
        let list = try PaperTests.list()
        let s = list.accounts[0].state(quotes: list.symbols, nowMs: 1_766_400_000_000)
        XCTAssertEqual(s.balance, 10_000); XCTAssertFalse(s.looksReal)
        XCTAssertTrue(s.engine.armed); XCTAssertTrue(s.engine.transportUp)
        XCTAssertEqual(try XCTUnwrap(s.specs["EURUSD"]).tickValue, 1, accuracy: 1e-9)
        XCTAssertEqual(s.orders.first?.ticket, 1_000_000_001)
        XCTAssertEqual(s.quotes["EURUSD"]?.ask, 1.1002)
    }

    func testClosedTradesPairUpAsDeals() throws {
        let deals = try PaperTests.list().accounts[0].deals().filter { $0.positionId == 1_766_399_940_000 }
        XCTAssertEqual(deals.map(\.entry), ["in", "out"])
        XCTAssertEqual(deals.map(\.side), ["buy", "sell"])
        XCTAssertEqual(deals.last?.profit, 1000)
    }

    func testAnOrderHasNoStopOrTargetUnlessGiven() throws {
        let d = OrderDraft(symbol: "EURUSD", buy: true, kind: "market", entry: 1.1, lots: 0.3, account: .paper(id: "7"))
        let body = try RawJSON.object(PaperOrders.body(d, id: "abc"))
        XCTAssertEqual(Set(body.keys), ["symbol", "side", "volume", "comment", "client_mutation_id"])
    }

    func testALostAnswerIsAskedAboutUnderTheSameNumber() async throws {
        var sent: [Data] = []
        let answer = try await PaperOrders.placeOnce(Data("x".utf8), wait: { _ in }) { body -> String in
            sent.append(body)
            if sent.count < 3 { throw HubError(status: sent.count == 1 ? 0 : 502, message: "lost") }
            return "in"
        }
        XCTAssertEqual(answer, "in"); XCTAssertEqual(sent.count, 3); XCTAssertEqual(Set(sent).count, 1)
    }

    func testItStopsAfterTwoResendsAndNeverResendsAfterANo() async {
        for (status, times) in [(0, 3), (500, 3), (400, 1), (404, 1)] {
            var sent = 0
            do {
                _ = try await PaperOrders.placeOnce(Data(), wait: { _ in }) { _ -> String in sent += 1; throw HubError(status: status, message: "no") }
                XCTFail("expected an error")
            } catch {}
            XCTAssertEqual(sent, times, "\(status)")
        }
    }

    func testTheFormSaysWhatIsWrong() throws {
        var f = PaperForm()
        XCTAssertNil(f.problem)
        f.use(preset: 1)
        XCTAssertEqual(f.name, "Paper 100k prop")
        XCTAssertEqual(try RawJSON.object(f.json())["daily_dd_limit_pct"] as? Double, 5)
        f.balance = "50"; XCTAssertEqual(f.problem, "The balance must be from 100 to 10,000,000.")
        f.balance = "1000"; f.leverage = "0"; XCTAssertEqual(f.problem, "The leverage must be from 1 to 2,000.")
        f.leverage = "10"; f.goal = "101"; XCTAssertNotNil(f.problem)
    }
}
