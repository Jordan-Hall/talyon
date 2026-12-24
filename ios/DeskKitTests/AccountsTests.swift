import XCTest
@testable import DeskKit

final class AccountsTests: XCTestCase {
    private func hub(_ json: String) throws -> [HubAccount] { try JSONDecoder().decode([HubAccount].self, from: Data(json.utf8)) }
    private func state(_ json: String) throws -> CoreState { try JSONDecoder().decode(CoreState.self, from: Data(json.utf8)) }

    func testMt5AndPaperShareOneList() throws {
        let mine = SavedMt5(login: 5, server: "Broker-Demo")
        let known = try hub(#"[{"id":1,"login":5,"server":"broker-demo"},{"id":2,"login":6,"server":"Broker-Live"}]"#)
        let paper = try PaperTests.list().accounts
        let lines = AccountList.lines(saved: [mine], hub: known, paper: paper, used: mine.key)
        XCTAssertEqual(lines.map(\.name), ["MT5 5", "MT5 6", "Practice"])
        XCTAssertEqual(lines.map(\.inUse), [true, false, false])
        // The second is known to the brand only: this phone asks for its password.
        XCTAssertEqual(lines.map(\.ready), [true, false, true])
        XCTAssertEqual(lines.map(\.hubId), [1, 2, nil])
        XCTAssertTrue(lines[0].detail.contains("Demo"))
        XCTAssertTrue(lines[1].detail.contains("Real money"))
        XCTAssertTrue(lines[2].detail.hasPrefix("Paper"))
    }

    func testAServerThatDoesNotSayDemoIsRealMoney() {
        XCTAssertTrue(SavedMt5.looksReal("Broker-Server 2"))
        XCTAssertFalse(SavedMt5.looksReal("Broker-DEMO"))
        XCTAssertFalse(SavedMt5.looksReal("Broker-Trial3"))
    }

    func testEachFailureSaysWhatHappened() {
        XCTAssertEqual(LoginFailure.of("login refused by the server", server: "S"), .refused)
        XCTAssertEqual(LoginFailure.of("cannot reach any access point", server: "S"), .noAnswer(server: "S"))
        XCTAssertEqual(LoginFailure.of("symbols could not be parsed", server: "S"), .notRead(server: "S"))
        XCTAssertEqual(LoginFailure.refused.title, "Login refused")
        XCTAssertEqual(LoginFailure.noAnswer(server: "S").title, "No answer")
        XCTAssertEqual(LoginFailure.notRead(server: "S").title, "Account not read")
    }

    func testARefusalEndsTheWatchAtOnceAndADropWaits() throws {
        let refused = try state(#"{"engine":{"transport_up":false,"broker_error":"login refused"}}"#)
        XCTAssertEqual(LoginWatch.look(refused, login: 5, server: "S", after: 1), .failed(.refused))
        let dropped = try state(#"{"engine":{"transport_up":false,"broker_error":"connection dropped"}}"#)
        XCTAssertEqual(LoginWatch.look(dropped, login: 5, server: "S", after: 1), .waiting)
        XCTAssertEqual(LoginWatch.look(dropped, login: 5, server: "S", after: LoginWatch.patience), .failed(.noAnswer(server: "S")))
        XCTAssertEqual(LoginWatch.look(nil, login: 5, server: "S", after: LoginWatch.patience), .failed(.noAnswer(server: "S")))
    }

    func testAnotherAccountsAnswerIsNotThisOnes() throws {
        let other = try state(#"{"login":9,"engine":{"transport_up":true}}"#)
        XCTAssertEqual(LoginWatch.look(other, login: 5, server: "S", after: 1), .waiting)
        let mine = try state(#"{"login":5,"engine":{"transport_up":true}}"#)
        XCTAssertEqual(LoginWatch.look(mine, login: 5, server: "S", after: 1), .ready)
    }
}
