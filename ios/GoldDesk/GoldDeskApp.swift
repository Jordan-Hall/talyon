import DeskKit
import SwiftUI

@main
struct GoldDeskApp: App {
    @StateObject private var model = AppModel(brand: Theme.brand, secrets: Keychain())
    /// The brand's gd-hub session; inert until a hub address is set.
    @StateObject private var hub = HubModel(brand: Theme.brand)
    @StateObject private var updater = IOSUpdaterModel(brand: Theme.brand)
    @StateObject private var lock = AppLock()
    @UIApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
    @Environment(\.scenePhase) private var scenePhase
    /// "system", "light" or "dark", chosen on Appearance.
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
                // Until the lock's own window is up, nothing shows here either.
                .opacity(lock.locked ? 0 : 1)
                .accessibilityHidden(lock.locked)
                .environmentObject(model)
                .environmentObject(hub)
                .environmentObject(updater)
                .onAppear {
                    lock.start()
                    model.hub = hub
                    PushDelegate.hub = hub
                    Task { await updater.check() }
                }
                .tint(Theme.accent)
                .preferredColorScheme(Appearance(rawValue: appearance)?.scheme)
        }
        .onChange(of: scenePhase) { _, phase in
            lock.phase(phase)
            switch phase {
            case .background:
                model.enteredBackground()
                hub.enteredBackground()
            case .active:
                model.hub = hub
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

/// What About asks, whichever app it is in.
typealias AppUpdater = IOSUpdaterModel

extension IOSUpdaterModel {
    var found: String? { offer?.manifest.version }
    var nothingFound: String { "No newer version was found." }
}
