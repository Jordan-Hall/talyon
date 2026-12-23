import XCTest
@testable import DeskKit

private final class AdminTransport: HubTransport {
    private let lock = NSLock()
    private var sent: [URLRequest] = []
    var requests: [URLRequest] { lock.lock(); defer { lock.unlock() }; return sent }
    private func keep(_ request: URLRequest) { lock.lock(); defer { lock.unlock() }; sent.append(request) }
    func send(_ request: URLRequest) async throws -> (Data, Int) { keep(request); return (Data("{}".utf8), 200) }
}

final class AdminDeskTests: XCTestCase {
    private func desk(_ tenant: String?) async throws -> (AdminDesk, AdminTransport) {
        let transport = AdminTransport()
        let auth = HubAuth(store: MemoryTokenStore()) { _ in hubTokens(2) }
        await auth.accept(hubTokens(1))
        return (AdminDesk(HubClient(baseURL: try XCTUnwrap(URL(string: "https://hub.example")), transport: transport, auth: auth), tenant: tenant), transport)
    }

    func testAnotherBrandIsNamedOnlyOnBrandPages() async throws {
        let (away, sent) = try await desk("other")
        _ = try await away.members("a b")
        try await away.setBrand("x", active: false)
        XCTAssertEqual(sent.requests[0].value(forHTTPHeaderField: "X-Tenant"), "other")
        XCTAssertNil(sent.requests[1].value(forHTTPHeaderField: "X-Tenant"))
        let (home, own) = try await desk(nil)
        _ = try await home.members("")
        XCTAssertNil(own.requests[0].value(forHTTPHeaderField: "X-Tenant"))
    }

    func testEraseIsConfirmedToTheServer() async throws {
        let (d, sent) = try await desk(nil)
        try await d.erase(5)
        XCTAssertEqual(sent.requests[0].url?.path, "/v1/admin/users/5/erase")
        XCTAssertEqual(try RawJSON.object(try XCTUnwrap(sent.requests[0].httpBody))["confirm"] as? String, "ERASE")
    }

    func testABadBrandIDIsNeverSent() async throws {
        let (d, sent) = try await desk(nil)
        do { try await d.addBrand(id: "Bad ID", name: "X", accent: "#d9a441"); XCTFail("expected a refusal") } catch {}
        XCTAssertTrue(sent.requests.isEmpty)
    }

    func testMT5Numbers() throws {
        XCTAssertEqual(try AdminMember.numbers("501, 502\n503"), [501, 502, 503])
        XCTAssertEqual(try AdminMember.numbers(" "), [])
        for bad in ["50x", "-5", "007"] { XCTAssertThrowsError(try AdminMember.numbers(bad)) }
    }

    func testMoney() {
        XCTAssertEqual(Pence.read("12.50"), 1250)
        XCTAssertEqual(Pence.read("19.99"), 1999)
        for bad in ["", "-1", "1.234", "1,000", "abc"] { XCTAssertNil(Pence.read(bad)) }
        XCTAssertEqual(Pence.words(1250), "\u{00A3}12.50", "a price is not a profit, so it has no arrow")
    }

    func testBrandIDs() {
        XCTAssertEqual(AdminBrand.idFrom("Gold & Co. 24"), "goldco24")
        XCTAssertTrue(AdminBrand.idValid("goldco24"))
        XCTAssertFalse(AdminBrand.idValid("a"))
        XCTAssertFalse(AdminBrand.colour("gold"))
    }

    func testOnlyPowersYouHaveCanBeGiven() {
        let held: Set<String> = ["users.view", "tenants.manage"]
        XCTAssertEqual(PowerWords.offered(held, platform: false), ["users.view"])
        XCTAssertEqual(Set(PowerWords.offered(held, platform: true)), held)
        XCTAssertEqual(PowerWords.label("new.power_here"), "new power here")
    }

    private var utc: Calendar { var c = Calendar(identifier: .gregorian); c.timeZone = TimeZone(identifier: "UTC") ?? .current; return c }

    func testMonthlyDatesSkipAShortMonth() throws {
        let first = try XCTUnwrap(utc.date(from: DateComponents(year: 2027, month: 1, day: 31, hour: 18)))
        let days = EventForm.later(first, .monthly, 3, utc).map { utc.dateComponents([.month, .day, .hour], from: $0) }
        XCTAssertEqual(days.map(\.month), [3, 5])
        XCTAssertEqual(days.map(\.day), [31, 31])
        XCTAssertEqual(days.map(\.hour), [18, 18])
    }

    func testAnEventAsSent() throws {
        var form = EventForm()
        XCTAssertThrowsError(try form.body(new: true))
        form.title = " Meet "; form.repeats = .weekly; form.dates = 3
        let d = try form.body(new: true, calendar: utc)
        XCTAssertEqual(d["title"] as? String, "Meet")
        XCTAssertTrue(d["capacity"] is NSNull, "no limit")
        XCTAssertTrue(d["cutoff_min"] is NSNull)
        XCTAssertEqual(((d["repeat"] as? JSONDoc)?["starts_ms"] as? [Int64])?.count, 2)
        XCTAssertNil(d["status"])
        XCTAssertNil(try form.body(new: false)["repeat"], "a saved event is not repeated again")
        form.online = true; form.join = "http://x.example"
        XCTAssertThrowsError(try form.body(new: true))
        form.online = false; form.ends = form.starts
        XCTAssertThrowsError(try form.body(new: true))
    }

    func testACallAndACourseAsSent() throws {
        var call = CallForm()
        call.title = "Gold"; call.join = "nope"
        XCTAssertThrowsError(try call.body(new: true))
        call.join = "https://x.example"
        XCTAssertEqual(try call.body(new: false)["status"] as? String, "scheduled")
        var course = CourseForm()
        course.id = "London Plan"; course.title = "London"; course.text = "Wait."
        XCTAssertEqual(try course.body()["id"] as? String, "london-plan")
        course.text = " "
        XCTAssertThrowsError(try course.body())
    }

    func testTopicsAreListedUnderTheirGroup() {
        let rows = [PlatformChannel(["id": 3, "name": "Alpha topic", "parent_id": 2, "topic_id": 9]), PlatformChannel(["id": 1, "name": "Beta"]),
                    PlatformChannel(["id": 2, "name": "General \u{2014} Zed"])]
        let listed = PlatformChannel.listed(rows)
        XCTAssertEqual(listed.map(\.id), [1, 2, 3])
        XCTAssertEqual(listed[2].place(listed), "Topic in Zed")
        XCTAssertEqual(listed[0].place(listed), "")
    }

    func testWhoIsComingFromAnOlderServer() {
        let a = Attendees(["going": [["id": 4]]])
        XCTAssertEqual(a.people.first?.name, "Member 4")
        XCTAssertEqual(a.booked, 1)
    }
}
