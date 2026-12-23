import XCTest
@testable import DeskKit

final class BatchResultTests: XCTestCase {
    func testCountsWhatWasChangedAndSaysWhyTheRestWasNot() throws {
        let result = try BatchResult.parse(Data(#"{"ok":true,"executed":[{"action":"move_stop","ticket":7,"ok":true,"error":null},{"action":"move_stop","ticket":8,"ok":false,"error":"Invalid stops"},{"action":"move_stop","ticket":9,"ok":false,"error":null}]}"#.utf8))
        XCTAssertEqual(result.changed, 1)
        XCTAssertEqual(result.asked, 3)
        XCTAssertEqual(result.stopWords, "Moved the stop to entry on 1 of 3 trades. Trade 8: Invalid stops. Trade 9: the broker refused it.")
    }

    func testNothingToMoveIsSaid() throws {
        let result = try BatchResult.parse(Data(#"{"ok":true,"executed":[]}"#.utf8))
        XCTAssertTrue(result.stopWords.hasPrefix("No stop was moved"))
        XCTAssertEqual(BatchResult(changed: 1, asked: 1).stopWords, "Moved the stop to entry on 1 trade.")
    }

    func testAnAnswerWithoutTheListIsNotTakenAsDone() {
        XCTAssertThrowsError(try BatchResult.parse(Data(#"{"ok":true}"#.utf8)))
    }

    func testTheRequestCarriesTheCushionTheEngineNeeds() {
        XCTAssertEqual(BatchResult.moveWinners["cushion_price"] as? Int, 0)
        XCTAssertEqual(BatchResult.moveWinners["kind"] as? String, "move_winners_to_be")
    }
}
