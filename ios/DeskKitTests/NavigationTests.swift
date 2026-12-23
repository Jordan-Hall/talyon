import XCTest
@testable import DeskKit

final class NavigationTests: XCTestCase {
    private let member = Viewer(), staff = Viewer(powers: Set(HubAdminSection.powers))
    private let everyone = Viewer(features: ["orderflow", "live_calls", "hubs_and_events", "trader_profiles"], powers: Set(HubAdminSection.powers))

    func testEveryPageIsInExactlyOnePlace() {
        let listed = AppMap.places.flatMap(\.views).map(\.page)
        XCTAssertEqual(listed.count, Set(listed).count)
        XCTAssertEqual(Set(listed).union([.settings]), Set(Page.allCases))
    }

    func testFiveTabsInOrder() {
        XCTAssertEqual(MainTab.allCases.map(\.label), ["Home", "Signals", "Chart", "Trades", "History"])
        for tab in MainTab.allCases { XCTAssertTrue(Page.allCases.contains { $0.tab == tab }) }
    }

    func testAdminIsOnlyForPeopleWhoRunTheBrand() {
        XCTAssertFalse(AppMap.places(for: member).contains { $0.key == "admin" })
        XCTAssertEqual(AppMap.places(for: staff).count, AppMap.places.count)
        XCTAssertEqual(AppMap.places(for: everyone), AppMap.places)
        XCTAssertEqual(AppMap.places(for: Viewer(powers: ["users.view"])).last?.views.map(\.page), [.admin])
        XCTAssertTrue(AppMap.search("branding", viewer: member, markets: []).isEmpty)
        XCTAssertEqual(AppMap.search("branding", viewer: staff, markets: []).first?.target, .page(.admin))
    }

    func testAPageTheBrandHasNotSwitchedOnIsNotListed() {
        func learn(_ on: Set<String>) -> [Page] { AppMap.places(for: Viewer(features: on)).first { $0.key == "learn" }?.views.map(\.page) ?? [] }
        XCTAssertEqual(learn([]), [.training])
        XCTAssertEqual(learn(["live_calls"]), [.training, .liveCalls])
        XCTAssertTrue(AppMap.search("footprint", viewer: member, markets: []).isEmpty)
        XCTAssertEqual(AppMap.search("footprint", viewer: Viewer(features: ["orderflow"]), markets: []).first?.target, .page(.orderFlow))
    }

    func testTheMenuHasOneRowForEachGroupAndLosesNoPage() {
        let menu = AppMap.menu(for: everyone)
        XCTAssertEqual(menu.groups.map(\.key), ["rules", "strategies", "scripts", "learn", "settings", "admin"])
        XCTAssertFalse((menu.groups + menu.tabs).contains { $0.line.isEmpty })
        // Every page is behind a row, or is a tab of its own.
        let reached = Set((menu.groups + menu.tabs).flatMap(\.views).map(\.page))
        for page in AppMap.places.flatMap(\.views).map(\.page) { XCTAssertTrue(reached.contains(page) || page == .trades, page.rawValue) }
        XCTAssertFalse(AppMap.places.flatMap(\.views).contains { $0.line.isEmpty })
    }

    func testStrategiesHasOneEntry() {
        let pages = AppMap.search("build", viewer: member, markets: []).filter { if case .page = $0.target { return true } else { return false } }
        XCTAssertEqual(pages.map(\.target), [.page(.strategies)])
    }

    func testPagesAreFoundByNameAndByOtherWords() {
        XCTAssertEqual(AppMap.search("market", viewer: member, markets: []).first?.label, "Markets")
        XCTAssertEqual(AppMap.search("nfp", viewer: member, markets: []).first?.target, .page(.calendar))
        XCTAssertEqual(AppMap.search("  ", viewer: member, markets: ["XAUUSD"]).count, AppMap.places(for: member).flatMap(\.views).count)
        XCTAssertTrue(AppMap.search("nfp zebra", viewer: member, markets: []).isEmpty)
    }

    func testAMarketTypedInFullComesFirst() {
        let markets = ["EURUSD", "XAUUSD"]
        XCTAssertEqual(AppMap.search("xauusd", viewer: member, markets: markets).first?.target, .market("XAUUSD"))
        XCTAssertEqual(AppMap.search("gold", viewer: member, markets: markets).map(\.target), [.market("XAUUSD")])
    }

    func testTheMainSearchFindsSettingsToo() {
        XCTAssertTrue(AppMap.search("breakeven", viewer: member, markets: []).contains { $0.label == "Auto breakeven" })
    }
}

final class SettingsIndexTests: XCTestCase {
    private let member = Viewer()

    func testIdsAreUniqueAndLabelsAreUniqueOnAPage() {
        XCTAssertEqual(Set(SettingsIndex.all.map(\.id)).count, SettingsIndex.all.count)
        XCTAssertEqual(Set(SettingsIndex.all.map { "\($0.page) \($0.label)" }).count, SettingsIndex.all.count)
        for s in SettingsIndex.all { XCTAssertEqual(SettingsIndex.setting(s.id), s) }
    }

    func testEverySettingIsOnAPageInTheMenu() {
        let pages = Set(AppMap.places.flatMap(\.views).map(\.page))
        for s in SettingsIndex.all { XCTAssertTrue(pages.contains(s.page), s.label) }
    }

    func testANameThatStartsWithTheWordComesFirst() {
        XCTAssertEqual(SettingsIndex.find("theme", viewer: member).first?.label, "Theme")
        XCTAssertEqual(SettingsIndex.find("trail", viewer: member).first?.label, "Trailing stop")
        XCTAssertEqual(SettingsIndex.find("colour blind", viewer: member).first?.label, "Colours for profit and loss")
    }

    func testEveryWordMustBeFoundAndNothingTypedFindsNothing() {
        XCTAssertTrue(SettingsIndex.find("", viewer: member).isEmpty)
        XCTAssertTrue(SettingsIndex.find("theme zebra", viewer: member).isEmpty)
        XCTAssertTrue(SettingsIndex.nothing(" zebra ").contains("\u{201C}zebra\u{201D}"))
    }

    func testAPageIsFoundByItsNameToo() {
        XCTAssertTrue(SettingsIndex.find("accounts", viewer: member).contains { $0.target == .page(.accounts) })
    }
}

final class SettingsHomeTests: XCTestCase {
    func testEverySettingsPageHasARowOnTheFront() {
        let rows = SettingsHome.groups.flatMap(\.rows)
        let shown = rows.compactMap { row -> Page? in if case let .page(page) = row.target { return page } else { return nil } }
        XCTAssertEqual(shown.count, Set(shown).count)
        let pages = AppMap.places.filter { ["settings", "rules"].contains($0.key) }.flatMap(\.views).map(\.page)
        XCTAssertEqual(Set(shown), Set(pages))
        for row in rows {
            if case let .setting(id) = row.target { XCTAssertNotNil(SettingsIndex.setting(id), id) }
            XCTAssertNotEqual(row.page, .settings)
        }
        XCTAssertEqual(Set(rows.map(\.title)).count, rows.count)
        XCTAssertEqual(SettingsHome.groups.map(\.title), ["Trading accounts", "You", "Trading", DeviceWords.mine, "Help"])
    }

    func testEachRowSaysWhatItIsSetToNow() {
        XCTAssertEqual(SettingsWords.arming(armed: false, paper: false, any: true), "Disarmed: nothing can be sent")
        XCTAssertEqual(SettingsWords.arming(armed: nil, paper: false, any: true), "Not connected")
        XCTAssertEqual(SettingsWords.arming(armed: true, paper: true, any: true), "Paper account: pretend money")
        XCTAssertEqual(SettingsWords.arming(armed: nil, paper: false, any: false), "Add an MT5 or paper account")
        XCTAssertEqual(SettingsWords.accounts(mt5: 2, paper: 0), "2 MT5")
        XCTAssertEqual(SettingsWords.accounts(mt5: 1, paper: 3), "1 MT5 \u{00B7} 3 paper")
        XCTAssertEqual(SettingsWords.accounts(mt5: 0, paper: 0), "No account yet")
        XCTAssertEqual(SettingsWords.signIn(nil), "Not signed in")
        XCTAssertEqual(SettingsWords.chart(oneClick: false, bar: .hidden), "1-click off \u{00B7} Buy and Sell hidden")
        XCTAssertEqual(SettingsWords.news(on: true, importance: "medium_high"), "News alerts: medium and high")
        XCTAssertEqual(SettingsWords.appearance(theme: "Dark", colourBlind: true), "Dark \u{00B7} Colour-blind palette")
    }
}
