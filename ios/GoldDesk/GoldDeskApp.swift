import DeskKit
import SwiftUI

@main
struct GoldDeskApp: App {
    @StateObject private var model = AppModel(brand: Theme.brand, secrets: Keychain())
    /// The brand's gd-hub session; inert until a hub address is set.
    @StateObject private var hub = HubModel(brand: Theme.brand)
    @StateObject private var updater = IOSUpdaterModel(brand: Theme.brand)
    @UIApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
    @Environment(\.scenePhase) private var scenePhase
    /// "system", "light" or "dark", chosen on the Engine page.
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue
    /// Nothing opens until the risk disclaimer is accepted (again when its version moves).
    @AppStorage(RiskDisclaimer.key) private var disclaimerAccepted = 0

    var body: some Scene {
        WindowGroup {
            Group {
                if disclaimerAccepted >= RiskDisclaimer.version {
                    RootView()
                } else {
                    RiskDisclaimerGate(brand: Theme.brand.name) { disclaimerAccepted = RiskDisclaimer.version }
                }
            }
                .environmentObject(model)
                .environmentObject(hub)
                .environmentObject(updater)
                .onAppear {
                    PushDelegate.hub = hub
                    Task { await updater.check() }
                }
                .tint(Theme.accent)
                .preferredColorScheme(Appearance(rawValue: appearance)?.scheme)
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .background:
                model.enteredBackground()
                hub.enteredBackground()
            case .active:
                Task { await model.becameActive() }
                Task { await hub.becameActive() }
                Task { await updater.check() }
            default: break
            }
        }
    }
}

@MainActor
final class IOSUpdaterModel: ObservableObject {
    @Published var offer: IOSUpdateOffer?
    private let feedURL: URL?
    private var lastCheck: Date = .distantPast

    init(brand: Brand) {
        let base = brand.defaultHubURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        if !base.isEmpty {
            self.feedURL = URL(string: "\(base)/pkg/ios/latest.json")
        } else {
            self.feedURL = nil
        }
    }

    func check(force: Bool = false) async {
        guard let url = feedURL else { return }
        if !force && Date().timeIntervalSince(lastCheck) < 3600 { return }
        lastCheck = Date()
        let info = Bundle.main.infoDictionary ?? [:]
        let version = (info["CFBundleShortVersionString"] as? String) ?? "1.0.0"
        let build = Int((info["CFBundleVersion"] as? String) ?? "1") ?? 1
        offer = await IOSAppUpdateChecker.check(feedURL: url, currentVersion: version, currentBuild: build)
    }

    func dismiss() {
        if offer?.mandatory != true { offer = nil }
    }
}

/// The theme the app draws in. System follows the phone.
enum Appearance: String, CaseIterable {
    case system, light, dark

    static let key = "appearance"

    var scheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }

    var label: String {
        switch self {
        case .system: return "System"
        case .light: return "Light"
        case .dark: return "Dark"
        }
    }
}

struct RootView: View {
    static let engineTab = 4
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var updater: IOSUpdaterModel
    @Environment(\.openURL) private var openURL
    @State private var tab = 0
    @State private var chartSymbol = ""
    /// Colours read the colour-blind setting when they are drawn; a new
    /// identity redraws every screen the moment it changes.
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false

    var body: some View {
        VStack(spacing: 0) {
            if let offer = updater.offer {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(offer.mandatory ? "Required update" : "Update available"): v\(offer.manifest.version)")
                            .font(.footnote.weight(.semibold))
                        if !offer.manifest.releaseNotes.isEmpty {
                            Text(offer.manifest.releaseNotes)
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    Spacer()
                    if let url = offer.destinationURL {
                        Button("Update") { openURL(url) }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.small)
                    }
                    if !offer.mandatory {
                        Button("Later") { updater.dismiss() }
                            .font(.caption)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(Theme.accent.opacity(0.16))
            }
            Group {
                if model.client == nil && !model.configured {
                    NavigationStack { ConnectView() }
                } else {
                    TabView(selection: $tab) {
                        NavigationStack { TradesView().statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Trades", systemImage: "list.bullet.rectangle") }.tag(0)
                        NavigationStack { MarketsView(onSelectSymbol: openChart).statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Markets", systemImage: "chart.line.uptrend.xyaxis") }.tag(6)
                        NavigationStack { ChartView(symbol: $chartSymbol).statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Chart", systemImage: "chart.bar.xaxis") }.tag(1)
                        NavigationStack { PineStudioView().statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Pine", systemImage: "chevron.left.forwardslash.chevron.right") }.tag(5)
                        NavigationStack { SignalsView().statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Signals", systemImage: "antenna.radiowaves.left.and.right") }.tag(2)
                        NavigationStack { HistoryView().statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("History", systemImage: "clock.arrow.circlepath") }.tag(3)
                        NavigationStack { EngineView().statusStrip { tab = RootView.engineTab } }
                            .tabItem { Label("Engine", systemImage: "bolt.shield") }.tag(RootView.engineTab)
                    }
                    .id(colourBlind)
                }
            }
        }
        .background(Theme.background.ignoresSafeArea())
    }

    /// Shows `symbol` on the chart. A brand with its own list of markets
    /// charts only those.
    private func openChart(_ symbol: String) {
        let shown = model.markets.label(symbol)
        guard model.brand.symbols.isEmpty || model.brand.symbols.contains(shown) else { return }
        chartSymbol = shown
        tab = 1
    }
}
