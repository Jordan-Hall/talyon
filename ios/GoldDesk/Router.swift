import DeskKit
import SwiftUI

/// Which page is open. The tabs, the menu, the search and every link between
/// pages go through here, so a page opens in the same place however it is asked for.
@MainActor
final class Router: ObservableObject {
    @Published var tab: MainTab = .home
    /// The page each tab with more than one is on.
    @Published var signalsPage: Page = .signals
    @Published var historyPage: Page = .history
    @Published var menuOpen = false
    @Published var menuPath: [MenuStop] = []
    /// The page of the menu on show, if it is on one.
    var menuPage: Page? { if case let .page(page)? = menuPath.last { return page } else { return nil } }
    /// The menu opens with the cursor in its search field.
    @Published var searching = false
    /// The market the chart should go to.
    @Published var chartMarket: String?
    /// The setting to scroll to, and a number that changes each time one is asked for.
    @Published private(set) var wanted: Setting?
    @Published private(set) var asks = 0
    /// Goes up to read the page on show again from the start.
    @Published var reads = 0
    /// The setting outlined now.
    @Published var lit: String?

    func open(_ page: Page) {
        if let place = page.tab {
            menuOpen = false
            if place == .signals { signalsPage = page }
            if place == .history { historyPage = page }
            tab = place
        } else {
            searching = false
            menuPath = [.page(page)]
            menuOpen = true
        }
    }

    /// From a list in the menu: Back leads to that list again.
    func push(_ page: Page) {
        if page.tab == nil, menuOpen, !menuPath.isEmpty { menuPath.append(.page(page)) } else { open(page) }
    }

    func open(_ setting: Setting) {
        wanted = setting
        asks += 1
        open(setting.page)
    }

    /// A setting's own row on the front of Settings.
    func push(_ setting: Setting) {
        wanted = setting
        asks += 1
        push(setting.page)
    }

    func open(market: String) {
        chartMarket = market
        open(.chart)
    }

    /// An order to put on the chart for the trader to check. It is never sent from here.
    @Published var chartDraft: OrderDraft?
    func open(draft: OrderDraft) {
        chartDraft = draft
        open(market: draft.symbol)
    }

    func open(_ found: Found) {
        switch found.target {
        case let .page(page): open(page)
        case let .setting(setting): open(setting)
        case let .market(name): open(market: name)
        }
    }

    func openMenu(search: Bool = false) {
        searching = search
        menuPath = []
        menuOpen = true
    }

    /// The setting this page should show now, once.
    func take(for page: Page) -> Setting? {
        guard let wanted, wanted.page == page else { return nil }
        self.wanted = nil
        return wanted
    }
}
