import AppKit
import DeskKit
import SwiftUI
import UserNotifications

/// Which window this is. Kept by macOS, so each opens again with its own charts.
struct WindowSeed: Codable, Hashable {
    static let first = "first"
    var id = UUID().uuidString
    /// Opened for charts: the sidebar starts closed.
    var chart = false
}

/// What every window shares: one sign-in, one engine, one set of studies.
@MainActor
final class MacSession: ObservableObject {
    static let shared = MacSession()

    let model = AppModel(brand: Theme.brand, secrets: Keychain())
    let hub = HubModel(brand: Theme.brand)
    let updater = AppUpdater(DesktopBrandProfile.active)
    let desk = ChartDesk()
    /// The last market a linked window went to, by group.
    @Published private(set) var linked: [LinkGroup: LinkedMarket] = [:]
    @Published private(set) var lastLink: LinkedMarket?
    /// What the chart in front shows, for the AI.
    @Published var looking = ChartDesk.Cell(market: "XAUUSD", timeframe: "M15")
    /// The window that was in front last, for an order the AI wrote down.
    var inFront = WindowSeed(id: WindowSeed.first)
    /// That order, until its window draws it. It is never sent from here.
    @Published var draft: OrderDraft?
    private var closing = false
    /// The windows that are open now.
    var open: Set<String> = []

    private init() {
        model.hub = hub
        desk.hub = hub
    }

    /// The first window is always the same one, so its charts are there again
    /// after quitting, also when macOS does not open windows again by itself.
    func nextWindow() -> WindowSeed { open.contains(WindowSeed.first) ? WindowSeed() : WindowSeed(id: WindowSeed.first) }

    func began() {
        updater.start()
        front()
    }

    /// Coming to the front looks again at anything that was lost. A refused login is left alone.
    func front() {
        Task { await model.becameActive() }
        Task { await hub.becameActive() }
    }

    func tell(_ link: LinkedMarket) {
        guard link.group != .none else { return }
        if let now = linked[link.group], now.market == link.market, now.timeframe == link.timeframe { return }
        linked[link.group] = link
        lastLink = link
    }

    // MARK: closing everything

    /// ⌃⇧X from any window, or with none open. It asks once, and says what is left.
    func closeEverything() {
        guard !closing else { return }
        guard model.client != nil else {
            say("No MT5 account is connected", "This closes what is open on MT5. Paper trades are closed on Trades.")
            return
        }
        // Not read yet is not the same as nothing open.
        let state = model.engineState
        let what = state.map { "\($0.positions.count) open and \($0.orders.count) waiting." } ?? "What is open has not been read yet."
        let ask = NSAlert()
        ask.alertStyle = .critical
        ask.messageText = state.map { "Close everything on MT5 \($0.login)?" } ?? "Close everything on the MT5 account?"
        ask.informativeText = "\(what) Every open trade closes at the market price now, whatever its profit or loss. Waiting orders are cancelled and trading is disarmed. This cannot be undone."
        ask.addButton(withTitle: "Close everything").hasDestructiveAction = true
        ask.addButton(withTitle: "Keep them open")
        NSApp.activate(ignoringOtherApps: true)
        closing = true
        guard ask.runModal() == .alertFirstButtonReturn else { closing = false; return }
        Task {
            let result = await model.closeEverything()
            closing = false
            say(result.done ? "Close everything" : "Not everything may be closed", result.words)
        }
    }

    /// From the Trading menu: asks first unless 1-click is on for this account.
    func moveWinners() {
        guard !closing, let account = model.account else { return }
        if let locked = model.tradingLocked { say("No stop was moved", locked); return }
        let count = (model.state?.positions ?? []).filter { $0.net > 0 }.count
        guard count > 0 else { say("No stop was moved", "No open trade is in profit."); return }
        closing = true
        if !desk.oneClick(account) {
            let ask = NSAlert()
            ask.messageText = MoveWinnersWords.ask(count)
            ask.informativeText = MoveWinnersWords.about
            ask.addButton(withTitle: "Move the stops")
            ask.addButton(withTitle: "Leave them")
            guard ask.runModal() == .alertFirstButtonReturn else { closing = false; return }
        }
        Task {
            let result = await model.moveWinners(on: account)
            closing = false
            say(MoveWinnersWords.title, result.words)
        }
    }

    private func say(_ title: String, _ words: String) {
        // Not from inside a task: prices and trades would stand still until it is closed.
        RunLoop.main.perform {
            MainActor.assumeIsolated {
                let alert = NSAlert()
                alert.messageText = title
                alert.informativeText = words
                alert.runModal()
            }
        }
    }
}

final class MacDelegate: NSObject, NSApplicationDelegate, UNUserNotificationCenterDelegate {
    private var stopping = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        UNUserNotificationCenter.current().delegate = self
        MainActor.assumeIsolated { MacSession.shared.began() }
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        MainActor.assumeIsolated { MacSession.shared.front() }
    }

    /// Closing a window leaves the engine watching its trades.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            guard !stopping else { return .terminateLater }
            let session = MacSession.shared
            if session.model.localEngineRunning, session.model.engineState?.engine.armed == true, !session.updater.installing {
                let ask = NSAlert()
                ask.messageText = "Quit while trading is armed?"
                ask.informativeText = "Trading is disarmed and nothing here watches your trades until you open the app and arm again. Stops and targets stay at your broker."
                ask.addButton(withTitle: "Quit")
                ask.addButton(withTitle: "Keep it open")
                guard ask.runModal() == .alertFirstButtonReturn else { return .terminateCancel }
            }
            stopping = true
            Task { @MainActor in
                await session.model.quit()
                sender.reply(toApplicationShouldTerminate: true)
            }
            return .terminateLater
        }
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler(notification.request.content.categoryIdentifier == "gd_news_release" ? [.banner, .list, .sound] : [])
    }
}

@main
struct MacApp: App {
    @NSApplicationDelegateAdaptor(MacDelegate.self) private var delegate
    @StateObject private var session = MacSession.shared

    var body: some Scene {
        WindowGroup(id: "main", for: WindowSeed.self) { seed in
            Gate { MacWindow(seed: seed.wrappedValue) }.modifier(Shared(session: session))
        } defaultValue: {
            session.nextWindow()
        }
        .defaultSize(width: 1280, height: 840)
        .commands { MacCommands(session: session) }

        Window("Ask your computer\u{2019}s AI", id: "ai") {
            Gate { AiHarnessView() }.modifier(Shared(session: session))
        }
        .defaultSize(width: 560, height: 720)
    }
}

/// Nothing opens until the risk disclaimer is accepted, again when its version moves.
private struct Gate<Content: View>: View {
    @AppStorage(RiskDisclaimer.key) private var accepted = 0
    @ViewBuilder var content: () -> Content

    var body: some View {
        if accepted >= RiskDisclaimer.version { content() } else {
            RiskDisclaimerGate(brand: Theme.brand.name) { accepted = RiskDisclaimer.version }.frame(minWidth: 480, minHeight: 520)
        }
    }
}

private struct Shared: ViewModifier {
    @ObservedObject var session: MacSession
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue

    func body(content: Content) -> some View {
        content
            .environmentObject(session)
            .environmentObject(session.model)
            .environmentObject(session.hub)
            .environmentObject(session.updater)
            .sharedLook()
            .preferredColorScheme(Appearance(rawValue: appearance)?.scheme)
    }
}

// MARK: - menus

struct MacCommands: Commands {
    @ObservedObject var session: MacSession
    @ObservedObject private var model: AppModel
    @FocusedObject private var router: Router?
    @FocusedObject private var desk: ChartDesk?
    @FocusedObject private var feeds: ChartFeeds?
    @Environment(\.openWindow) private var openWindow

    init(session: MacSession) {
        self.session = session
        model = session.model
    }

    private var index: Int { desk.map { min($0.active, $0.grid.count - 1) } ?? 0 }
    private var feed: ChartFeed? { feeds?.all[index] }
    private var onChart: Bool { router?.showing == .chart }

    var body: some Commands {
        CommandGroup(after: .newItem) {
            Button("New chart window") { openWindow(id: "main", value: WindowSeed(chart: true)) }.keyboardShortcut("n", modifiers: [.command, .shift])
        }
        CommandGroup(replacing: .appSettings) {
            Button("Settings\u{2026}") { router?.open(.settings) }.keyboardShortcut(",").disabled(router == nil)
        }
        CommandGroup(after: .appInfo) {
            Button("Check for an update\u{2026}") {
                if let setting = SettingsIndex.setting("about.version") { router?.open(setting) }
                Task { await session.updater.check(force: true) }
            }
            .disabled(router == nil)
        }
        CommandMenu("Go") {
            Group {
                ForEach(Array(MainTab.allCases.enumerated()), id: \.element) { i, tab in
                    Button(tab.label) { router?.show(tab) }.keyboardShortcut(KeyEquivalent(Character("\(i + 1)")))
                }
                Divider()
                Button("Accounts and arming") { router?.open(.accounts) }.keyboardShortcut("0")
                Button("Search\u{2026}") { router?.searching = true }.keyboardShortcut("k")
                Button("Back") { router?.back() }.keyboardShortcut("[").disabled(router?.canGoBack != true)
                Button("Read everything again") { router?.again(session) }.keyboardShortcut("r")
            }
            .disabled(router == nil)
            Divider()
            Button("Ask your computer\u{2019}s AI") { openWindow(id: "ai") }.keyboardShortcut("a", modifiers: [.command, .option])
        }
        CommandMenu("Chart") {
            Group {
                Button("Zoom in") { zoom(1.4) }.keyboardShortcut("+")
                Button("Zoom out") { zoom(1 / 1.4) }.keyboardShortcut("-")
                Button("Latest candle") { if let feed { feed.view.showLatest(feed.shown.count) } }.keyboardShortcut(.rightArrow, modifiers: [.command, .option])
                Button("Fit prices") { feed?.view.range = nil }.keyboardShortcut("f", modifiers: [.command, .option])
                Divider()
                Button("Market\u{2026}") { feeds?.asked = .market }.keyboardShortcut("m", modifiers: [.command, .option])
                Button("Studies and scripts\u{2026}") { feeds?.asked = .studies }.keyboardShortcut("s", modifiers: [.command, .option])
                Button("Layout\u{2026}") { feeds?.asked = .layout }.keyboardShortcut("l", modifiers: [.command, .option])
            }
            .disabled(!onChart)
            Menu("Draw") {
                if let feed, let desk { DrawItems(feed: feed, desk: desk, clear: { feeds?.clearing = true }) }
            }
            .disabled(!onChart)
            Group {
                Button("Undo drawing") { if let feed, let desk { feed.undo(desk) } }.keyboardShortcut("z", modifiers: [.command, .option])
                Button("Redo drawing") { if let feed, let desk { feed.undo(desk, forward: true) } }.keyboardShortcut("z", modifiers: [.command, .option, .shift])
                Button("Compare with a market\u{2026}") { feeds?.asked = .compare }
                Button("Saved views\u{2026}") { feeds?.asked = .views }.keyboardShortcut("v", modifiers: [.command, .option])
                Button("Bar replay, on or off") { if let feed, let desk { if feed.replay == nil { feed.startReplay(desk.live) } else { feed.stopReplay(desk.live) } } }
                    .keyboardShortcut("p", modifiers: [.command, .option])
            }
            .disabled(!onChart)
            Menu("Timeframe") {
                ForEach(Array(ChartDesk.timeframes.enumerated()), id: \.element) { i, tf in
                    Button(ChartWords.timeframe(tf)) { if let desk, desk.cells.indices.contains(index) { desk.cells[index].timeframe = tf } }
                        .keyboardShortcut(KeyEquivalent(Character("\(i + 1)")), modifiers: [.command, .option])
                }
            }
            .disabled(!onChart)
            Menu("Charts on screen") {
                ForEach(ChartGrid.allCases, id: \.self) { grid in Button(grid.label) { desk?.grid = grid } }
            }
            .disabled(!onChart)
        }
        CommandMenu("Trading") {
            Group {
                Button("\u{25B2} Buy\u{2026}") { ticket(true) }.keyboardShortcut("b", modifiers: [.command, .shift])
                Button("\u{25BC} Sell\u{2026}") { ticket(false) }.keyboardShortcut("s", modifiers: [.command, .shift])
                Button("Order at a price\u{2026}") { if feed?.replay == nil { feeds?.asked = .order } else { feed?.note = ChartReplay.blocked } }.keyboardShortcut("o", modifiers: [.command, .shift])
            }
            .disabled(!onChart)
            Divider()
            Button("Arm\u{2026}") { if let setting = SettingsIndex.setting("accounts.arm") { router?.open(setting) } }
                .disabled(router == nil || model.engineState?.engine.armed == true)
            Button("Disarm now") { Task { await model.disarm() } }.keyboardShortcut("d", modifiers: [.control, .shift])
                .disabled(model.engineState?.engine.armed != true)
            Divider()
            Button(MoveWinnersWords.title + "\u{2026}") { session.moveWinners() }.keyboardShortcut("e", modifiers: [.control, .shift])
                .disabled(model.account == nil)
            Button("Close everything\u{2026}") { session.closeEverything() }.keyboardShortcut("x", modifiers: [.control, .shift])
        }
    }

    private func zoom(_ by: Double) {
        guard let feed else { return }
        feed.view = feed.view.zoomed(by: by, at: Double(feed.view.plot.width), count: feed.shown.count)
    }

    /// Opens the order under the chart, at the size used last and with no stop
    /// or target. A shortcut alone never sends one.
    private func ticket(_ buy: Bool) {
        guard let feed, !feed.sending else { return }
        guard feed.replay == nil else { feed.note = ChartReplay.blocked; return }
        if let locked = model.tradingLocked { feed.note = locked; return }
        guard let account = model.account, let symbol = feed.key?.symbol, let quote = model.quotes[symbol], quote.bid > 0, quote.ask > 0 else {
            feed.note = "Waiting for a live price."
            return
        }
        feed.putAway()
        feed.draft = OrderDraft(symbol: symbol, buy: buy, kind: "market", entry: buy ? quote.ask : quote.bid,
                                lots: ChartLots.read(symbol, model.state?.specs[symbol]), account: account)
    }
}
