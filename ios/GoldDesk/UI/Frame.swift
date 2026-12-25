import DeskKit
import SwiftUI

#if os(iOS)
/// Five tabs, and one menu for everything else.
struct RootView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var updater: IOSUpdaterModel
    @StateObject private var router = Router()
    @StateObject private var chart = ChartDesk()
    @State private var quickAiOpen = false
    /// Colours read the colour-blind setting when they are drawn; a new
    /// identity redraws every screen the moment it changes.
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false
    /// Compact when an iPhone is on its side: the chart then has the screen to itself.
    @Environment(\.verticalSizeClass) private var tall

    var body: some View {
        VStack(spacing: 0) {
            if let offer = updater.offer { UpdateBanner(offer: offer) }
            ZStack(alignment: tall == .compact ? .topTrailing : .bottomTrailing) {
                tabs.id(colourBlind)
                Button { quickAiOpen = true } label: {
                    if tall == .compact {
                        Label("AI", systemImage: "sparkles")
                            .font(.caption.weight(.semibold))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(Theme.accent)
                            .foregroundStyle(Theme.onAccent)
                            .clipShape(Capsule())
                            .shadow(color: .black.opacity(0.28), radius: 6, y: 2)
                    } else {
                        Label("Ask AI", systemImage: "sparkles")
                            .font(.subheadline.weight(.semibold))
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(Theme.accent)
                            .foregroundStyle(Theme.onAccent)
                            .clipShape(Capsule())
                            .shadow(color: .black.opacity(0.28), radius: 8, y: 4)
                    }
                }
                .padding(.trailing, tall == .compact ? 64 : 14)
                .padding(.top, tall == .compact ? 8 : 0)
                .padding(.bottom, tall == .compact ? 0 : 64)
                .accessibilityLabel("Open AI assistant")
            }
        }
        .background(Theme.background.ignoresSafeArea())
        .sheet(isPresented: $quickAiOpen) {
            NavigationStack {
                AskAIView()
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Done") { quickAiOpen = false }
                        }
                    }
            }
            .environmentObject(model).environmentObject(hub).environmentObject(router).environmentObject(chart)
            .tint(Theme.accent)
        }
        .fullScreenCover(isPresented: $router.menuOpen) {
            MenuSheet()
                .environmentObject(model).environmentObject(hub).environmentObject(updater).environmentObject(router).environmentObject(chart)
                .tint(Theme.accent)
                .id(colourBlind)
        }
        .environmentObject(router)
        .environmentObject(chart)
        .task(id: "\(hub.signedIn)|\(hub.email)") {
            chart.hub = hub
            await chart.load()
        }
    }

    private var tabs: some View {
        TabView(selection: $router.tab) {
            tab(.home, "house") { HomeView() }
            tab(.signals, "antenna.radiowaves.left.and.right") { SignalsView() }
            // The chart has one row of its own above it, with the menu on it.
            NavigationStack { ChartScreen(alone: tall == .compact).statusStrip(hidden: tall == .compact) { router.open(.accounts) }
                .toolbar(.hidden, for: .navigationBar).toolbar(tall == .compact ? .hidden : .automatic, for: .tabBar) }
                .tabItem { Label(MainTab.chart.label, systemImage: "chart.bar.xaxis") }
                .tag(MainTab.chart)
            tab(.trades, "list.bullet.rectangle") { TradesView() }
            tab(.history, "clock.arrow.circlepath") { HistoryView() }
        }
    }

    private func tab<Content: View>(_ place: MainTab, _ icon: String, @ViewBuilder content: () -> Content) -> some View {
        NavigationStack {
            content()
                .statusStrip { router.open(.accounts) }
                .smallTitle()
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { router.openMenu() } label: { Label("Menu", systemImage: "line.3.horizontal").labelStyle(.titleAndIcon) }
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { router.openMenu(search: true) } label: { Label("Search", systemImage: "magnifyingglass") }
                    }
                }
        }
        .tabItem { Label(place.label, systemImage: icon) }
        .tag(place)
    }
}

struct UpdateBanner: View {
    @EnvironmentObject private var updater: IOSUpdaterModel
    @Environment(\.openURL) private var openURL
    var offer: IOSUpdateOffer

    var body: some View {
        HStack(spacing: Theme.Space.s) {
            VStack(alignment: .leading, spacing: 2) {
                Text("\(offer.mandatory ? "Required update" : "Update available"): \(offer.manifest.version)").textRole(.titleS)
                if !offer.manifest.releaseNotes.isEmpty {
                    Text(offer.manifest.releaseNotes).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
            if let url = offer.destinationURL {
                Button("Update") { openURL(url) }.buttonStyle(.borderedProminent).foregroundStyle(Theme.onAccent).frame(minHeight: Theme.minTap)
            }
            if !offer.mandatory {
                Button("Later") { updater.dismiss() }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
            }
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.vertical, Theme.Space.xs)
        .background(Theme.surfaceRaised)
    }
}

/// The menu, over the whole screen: the search, the account, then one row for
/// each group. A group opens as a page of its own; Settings goes straight there.
struct MenuSheet: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var query = ""
    @FocusState private var typing: Bool

    private var asked: String { query.trimmingCharacters(in: .whitespaces) }

    var body: some View {
        NavigationStack(path: $router.menuPath) {
            List {
                Section {
                    HStack {
                        Image(systemName: "magnifyingglass").foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                        TextField("Search markets, pages and settings", text: $query)
                            .focused($typing)
                            .autocorrectionDisabled()
                            .asTyped()
                            .submitLabel(.search)
                            .onSubmit { if let first = results.first, !asked.isEmpty { router.open(first) } }
                        if !query.isEmpty { ClearButton { query = "" } }
                    }
                    .frame(minHeight: Theme.minTap)
                }
                if asked.isEmpty { front } else { found }
            }
            .navigationTitle(model.brand.name)
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { closeButton } }
            .navigationDestination(for: MenuStop.self) { stop in
                Group {
                    switch stop {
                    case let .group(key): MenuGroupPage(place: AppMap.places(for: hub.viewer).first { $0.key == key })
                    case let .page(page): PageScreen(page: page)
                    }
                }
                .toolbar { ToolbarItem(placement: .confirmationAction) { closeButton } }
            }
        }
        .onAppear { typing = router.searching }
    }

    private var closeButton: some View { Button("Close") { router.menuOpen = false } }

    private var results: [Found] { AppMap.search(query, viewer: hub.viewer, markets: marketNames) }

    private var marketNames: [String] {
        let known = model.state?.specs.keys.sorted() ?? []
        let names = model.markets.offer(known).map { model.markets.label($0) }
        return names.isEmpty ? MarketsView.usual : names
    }

    @ViewBuilder private var front: some View {
        let menu = AppMap.menu(for: hub.viewer)
        Section {
            MenuRow(icon: "person.crop.circle", title: model.accountName, line: SettingsWords.arming(armed: model.state?.engine.armed, paper: model.onPaper, any: model.hasAccount)) { router.open(.accounts) }
        }
        Section { ForEach(menu.groups) { row($0) } }
        Section { ForEach(menu.tabs) { row($0) } } header: { Text("More on the five tabs") }
    }

    private func row(_ place: Place) -> some View {
        MenuRow(icon: place.icon, title: place.label, line: place.line) {
            // One page, or its own front, needs no list in between.
            if place.key == "settings" { router.open(.settings) }
            else if place.views.count == 1, let only = place.views.first { router.open(only.page) }
            else { router.menuPath = [.group(place.key)] }
        }
    }

    @ViewBuilder private var found: some View {
        let rows = results
        Section {
            if rows.isEmpty { Text(AppMap.nothing(query)).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in FoundRow(found: row) { router.open(row) } }
        }
    }
}

/// One group of the menu.
struct MenuGroupPage: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    /// Nil when the brand has just switched it off.
    var place: Place?

    var body: some View {
        List {
            if let place {
                ForEach(place.views) { view in
                    MenuRow(icon: nil, title: view.label,
                            line: view.page == .signals && !model.signals.pending.isEmpty ? "\(model.signals.pending.count) waiting for you" : view.line) { router.push(view.page) }
                }
            } else {
                Text("This is not switched on for you now.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
        }
        .navigationTitle(place?.label ?? "Menu")
        .smallTitle()
    }
}

#endif

/// A row that opens something: a picture, its name and a quieter line.
struct MenuRow: View {
    var icon: String?
    var title: String
    var line: String
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: Theme.Space.m) {
                if let icon { Image(systemName: icon).foregroundStyle(Theme.accent).frame(width: 28).accessibilityHidden(true) }
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).textRole(.titleS).foregroundStyle(Theme.text)
                    if !line.isEmpty { Text(line).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(2) }
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
            }
            .frame(maxWidth: .infinity, minHeight: Theme.minTap + 8, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

struct FoundRow: View {
    var found: Found
    var open: () -> Void

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 2) {
                Text(found.label).textRole(.bodyL).foregroundStyle(Theme.text)
                if !found.place.isEmpty { Text(found.place).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

struct ClearButton: View {
    var action: () -> Void
    var body: some View {
        Button(action: action) { Image(systemName: "xmark.circle.fill").frame(width: Theme.minTap, height: Theme.minTap) }
            .buttonStyle(.plain)
            .foregroundStyle(Theme.textMuted)
            .accessibilityLabel("Clear the search")
    }
}

/// One page that opens from the menu.
struct PageScreen: View {
    @EnvironmentObject private var router: Router
    var page: Page

    var body: some View {
        content
            .navigationTitle(AppMap.label(page))
            .smallTitle()
    }

    @ViewBuilder private var content: some View {
        switch page {
        case .calendar: CalendarView()
        case .markets: MarketsView { router.open(market: $0) }
        case .alerts: AlertsView()
        case .rules: RulesView()
        case .management: ManagementView()
        case .guardian: GuardianView()
        case .pine: PineStudioView()
        case .marketplace: MarketplaceView()
        case .settings: SettingsHomeView()
        case .accounts: AccountsView()
        case .profile: ProfileView()
        case .notifications: NotificationsView()
        case .chartSettings: ChartSettingsView()
        case .appearance: AppearanceView()
        case .engine: EnginePage()
        case .about: AboutView()
        case .orderFlow: OrderFlowView()
        case .ai: AskAIView()
        case .copier: CopierView()
        case .strategies: StrategiesView()
        case .training: TrainingView()
        case .liveCalls: LiveCallsView()
        case .events: EventsView()
        case .traders: TradersView()
        case .admin: HubAdminView()
        case .monitor: MonitorView()
        // These are on the tabs; the router never sends them here.
        case .home, .signals, .pastSignals, .channels, .chart, .trades, .history, .performance: EmptyView()
        }
    }
}
