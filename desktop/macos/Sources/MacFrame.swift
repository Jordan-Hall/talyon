import AppKit
import DeskKit
import SwiftUI

// On a Mac there is room for everything at once: the pages that open from the
// iPhone's menu sit in the sidebar, and open in the same place as the rest.
extension Router {
    /// The page on show.
    var showing: Page {
        if menuOpen, let page = menuPage { return page }
        switch tab {
        case .home: return .home
        case .signals: return signalsPage
        case .chart: return .chart
        case .trades: return .trades
        case .history: return historyPage
        }
    }
    var canGoBack: Bool { menuOpen && menuPath.count > 1 }

    func show(_ place: MainTab) { menuOpen = false; tab = place }

    func back() { if canGoBack { menuPath.removeLast() } }

    /// Reads the account again and draws the page afresh.
    func again(_ session: MacSession) {
        session.front()
        Task { await session.model.refresh() }
        reads += 1
    }
}

/// One window: the sidebar, the page, and charts of its own.
struct MacWindow: View {
    @EnvironmentObject private var session: MacSession
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @Environment(\.controlActiveState) private var front
    @StateObject private var router = Router()
    @StateObject private var desk: ChartDesk
    @StateObject private var feeds = ChartFeeds()
    @State private var columns: NavigationSplitViewVisibility
    @SceneStorage("tab") private var tab = ""
    @SceneStorage("link") private var link = LinkGroup.none
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false
    private let seed: WindowSeed

    init(seed: WindowSeed) {
        self.seed = seed
        _desk = StateObject(wrappedValue: ChartDesk(window: seed.id, of: MacSession.shared.desk))
        _columns = State(initialValue: seed.chart ? .detailOnly : .all)
    }

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar().navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 300)
        } detail: {
            VStack(spacing: 0) {
                MacUpdateBanner()
                page
            }
            .background(Theme.background)
            .toolbar { tools }
        }
        .id(colourBlind)
        .frame(minWidth: 640, minHeight: 480)
        .sheet(isPresented: $router.searching) {
            SearchSheet().environmentObject(session).environmentObject(model).environmentObject(hub).environmentObject(router).sheetRoom(width: 560, height: 520)
        }
        .environmentObject(router)
        .environmentObject(desk)
        .focusedSceneObject(router)
        .focusedSceneObject(desk)
        .focusedSceneObject(feeds)
        .onAppear {
            session.open.insert(seed.id)
            if seed.chart { router.tab = .chart } else if let last = MainTab(rawValue: tab) { router.tab = last }
        }
        .onDisappear { session.open.remove(seed.id) }
        .onChange(of: router.tab) { _, now in tab = now.rawValue }
        .task(id: "\(hub.signedIn)|\(hub.email)") { await desk.load() }
        .onChange(of: cell) { before, _ in
            // The first charts are only filled in: that is no reason to move the other windows.
            if before == nil, let there = session.linked[link] { follow(there) } else { tell() }
        }
        .onChange(of: front, initial: true) { _, now in
            guard now == .key else { return }
            session.inFront = seed
            if let cell { session.looking = cell }
        }
        .onChange(of: session.draft, initial: true) { _, draft in
            guard let draft, session.inFront.id == seed.id else { return }
            session.draft = nil
            router.open(draft: draft)
        }
        .onChange(of: link, initial: true) { _, group in desk.link = group }
        .onChange(of: link) { _, group in
            if let there = session.linked[group] { follow(there) } else { tell() }
        }
        .onChange(of: session.lastLink) { _, change in if let change, change.moves(seed.id, in: link) { follow(change) } }
    }

    // MARK: the page

    private var page: some View {
        // Each place keeps its own way back; the chart's candles and drawings
        // are held by the window, so leaving it loses nothing.
        NavigationStack {
            Group {
                if router.menuOpen, let page = router.menuPage {
                    PageScreen(page: page).frame(maxWidth: 980).frame(maxWidth: .infinity)
                } else {
                    switch router.tab {
                    case .home: HomeView().frame(maxWidth: 1100).frame(maxWidth: .infinity)
                    case .signals: SignalsView().frame(maxWidth: 980).frame(maxWidth: .infinity)
                    case .chart: ChartScreen(feeds: feeds)
                    case .trades: TradesView().frame(maxWidth: 1100).frame(maxWidth: .infinity)
                    case .history: HistoryView().frame(maxWidth: 1100).frame(maxWidth: .infinity)
                    }
                }
            }
            .statusStrip { router.open(.accounts) }
        }
        .id("\(router.menuOpen ? router.showing.rawValue : router.tab.rawValue)|\(router.reads)")
    }

    @ToolbarContentBuilder private var tools: some ToolbarContent {
        ToolbarItem(placement: .navigation) {
            if router.canGoBack { Button { router.back() } label: { Label("Back", systemImage: "chevron.left") }.help("Back") }
        }
        ToolbarItemGroup(placement: .primaryAction) {
            if router.showing == .chart {
                Picker("Link this window", selection: $link) {
                    ForEach(LinkGroup.allCases, id: \.self) { Text($0.label).tag($0) }
                }
                .pickerStyle(.menu)
                .help("Windows in the same group go to the same market and timeframe")
            }
            Button { router.open(.accounts) } label: { Text(model.accountName) }.help("Switch account, or arm it")
            Button { router.searching = true } label: { Label("Search", systemImage: "magnifyingglass") }.help("Search pages, markets and settings (\u{2318}K)")
        }
    }

    // MARK: linked windows

    private var cell: ChartDesk.Cell? { desk.cells.indices.contains(desk.active) ? desk.cells[desk.active] : nil }

    private func tell() {
        guard let cell else { return }
        if front == .key { session.looking = cell }
        session.tell(LinkedMarket(group: link, market: cell.market, timeframe: cell.timeframe, from: seed.id))
    }

    private func follow(_ change: LinkedMarket) {
        guard desk.cells.indices.contains(desk.active) else { return }
        let next = ChartDesk.Cell(market: change.market, timeframe: change.timeframe)
        if desk.cells[desk.active] != next { desk.cells[desk.active] = next }
    }
}

/// The five places, then everything else this person may open.
private struct Sidebar: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @Environment(\.openWindow) private var openWindow

    private enum Row: Hashable { case tab(MainTab), page(Page) }

    private var chosen: Binding<Row?> {
        Binding(get: { router.menuOpen ? .page(settings.contains(router.showing) ? .settings : router.showing) : .tab(router.tab) }, set: { row in
            switch row {
            case let .tab(tab): router.show(tab)
            case let .page(page): router.open(page)
            case nil: break
            }
        })
    }

    /// Settings is one row: its pages are on its own front.
    private var settings: [Page] { AppMap.place("settings")?.views.map(\.page) ?? [] }

    private var rest: [Place] {
        AppMap.places(for: hub.viewer).compactMap { place in
            var more = place
            more.views = place.views.filter { $0.page.tab == nil }
            return more.views.isEmpty ? nil : more
        }
    }

    var body: some View {
        List(selection: chosen) {
            Section {
                ForEach(AppMap.places.filter { MainTab(rawValue: $0.key) != nil }) { place in
                    Label(place.label, systemImage: place.icon)
                        .badge(place.key == "signals" ? model.signals.pending.count : 0)
                        .tag(Row.tab(MainTab(rawValue: place.key) ?? .home))
                }
            }
            Section("Menu") {
                ForEach(rest) { place in
                    if place.key == "settings" {
                        Label(place.label, systemImage: place.icon).tag(Row.page(.settings))
                    } else if place.views.count == 1, let only = place.views.first {
                        Label(only.label, systemImage: place.icon).tag(Row.page(only.page))
                    } else {
                        MenuGroup(place: place) {
                            ForEach(place.views) { view in Text(view.label).tag(Row.page(view.page)) }
                        }
                    }
                }
                Button { openWindow(id: "ai") } label: { Label("Ask your computer\u{2019}s AI", systemImage: "text.bubble") }.buttonStyle(.plain)
            }
        }
        .listStyle(.sidebar)
        .navigationTitle(model.brand.name)
    }
}

private struct MenuGroup<Rows: View>: View {
    @EnvironmentObject private var router: Router
    var place: Place
    @ViewBuilder var rows: () -> Rows
    @State private var open = false

    private var here: Bool { router.menuOpen && place.views.contains { $0.page == router.showing } }

    var body: some View {
        DisclosureGroup(isExpanded: $open) { rows() } label: { Label(place.label, systemImage: place.icon) }
            // Wherever a link leads, the sidebar shows where that is.
            .onChange(of: here, initial: true) { _, now in if now { open = true } }
    }
}

/// ⌘K: pages, settings and markets by what people call them.
private struct SearchSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @FocusState private var typing: Bool

    private var results: [Found] {
        let known = model.markets.offer(model.state?.specs.keys.sorted() ?? []).map { model.markets.label($0) }
        return AppMap.search(query, viewer: hub.viewer, markets: known.isEmpty ? MarketsView.usual : known)
    }

    var body: some View {
        let rows = results
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            HStack(spacing: Theme.Space.s) {
                TextField("Search pages, markets and settings", text: $query).focused($typing).fieldBox()
                    .onSubmit { if let first = rows.first, !query.trimmingCharacters(in: .whitespaces).isEmpty { go(first) } }
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if rows.isEmpty { Text(AppMap.nothing(query)).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in FoundRow(found: row) { go(row) } }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(Theme.Space.l)
        .background(Theme.background)
        .onAppear { typing = true }
    }

    private func go(_ found: Found) {
        dismiss()
        router.open(found)
    }
}
