import CryptoKit
import DeskKit
import Foundation
import UIKit
import UserNotifications

/// The app's one session: where the engine is, the client that talks to it,
/// and the account state it last reported. Every screen reads the same HTTP
/// API whether the engine is the owner's desk or this app's own.
@MainActor
final class AppModel: ObservableObject {
    let brand: Brand
    private let secrets: SecretStore
    private let defaults = UserDefaults.standard

    @Published private(set) var client: DeskClient?
    @Published private(set) var state: CoreState?
    /// True while `/state` answers; false shows the last values as stale.
    @Published private(set) var connected = false
    @Published private(set) var connecting = false
    @Published var lastError: String?
    @Published var newsAlertProblem: String?
    /// The in-app engine's lifecycle, for the Engine page.
    @Published private(set) var localEngineRunning = false
    /// What is waiting, the signal trades that are open, and each channel's
    /// mode and rules. Trades reads it for the desk line, Signals for the rest.
    @Published private(set) var signals = SignalsState()
    /// Nil until `/signals` has been asked; false when it failed.
    @Published private(set) var signalsLoaded: Bool?

    private var poller: Task<Void, Never>?

    // Saved connection settings. Secrets are in the Keychain only.
    @Published var mode: ConnectionMode { didSet { defaults.set(mode.rawValue, forKey: "mode") } }
    @Published var deskURL: String { didSet { defaults.set(deskURL, forKey: "deskURL") } }
    /// "native", "webterm" or "bridge" for the in-app engine, as the owner
    /// chose it; empty until they have. Nothing picks one for them.
    @Published var brokerKind: String { didSet { defaults.set(brokerKind, forKey: "brokerKind") } }
    @Published var mtLogin: String { didSet { defaults.set(mtLogin, forKey: "mtLogin") } }
    @Published var mtServer: String { didSet { defaults.set(mtServer, forKey: "mtServer") } }
    @Published var bridgeURL: String { didSet { defaults.set(bridgeURL, forKey: "bridgeURL") } }

    init(brand: Brand, secrets: SecretStore) {
        self.brand = brand
        self.secrets = secrets
        // `self` cannot be read until every stored property is set.
        let saved = UserDefaults.standard
        mode = ConnectionMode(rawValue: saved.string(forKey: "mode") ?? "") ?? .desk
        deskURL = saved.string(forKey: "deskURL") ?? brand.defaultDeskURL
        brokerKind = BrokerKind.saved(saved.string(forKey: "brokerKind"), bridgeAllowed: brand.supportsTerminalBridge)?.rawValue ?? ""
        mtLogin = saved.string(forKey: "mtLogin") ?? ""
        mtServer = saved.string(forKey: "mtServer") ?? ""
        bridgeURL = saved.string(forKey: "bridgeURL") ?? ""
    }

    var deskToken: String {
        get { secrets.read("deskToken") ?? "" }
        set { secrets.write("deskToken", newValue) }
    }
    var mtPassword: String {
        get { secrets.read("mtPassword") ?? "" }
        set { secrets.write("mtPassword", newValue) }
    }
    var bridgeToken: String {
        get { secrets.read("bridgeToken") ?? "" }
        set { secrets.write("bridgeToken", newValue) }
    }
    /// The native connection bundle for the account on Connect, as the hub
    /// served it. Kept in the Keychain with the password.
    var nativeBundle: NativeBundle? {
        get { secrets.read("nativeBundle").flatMap { try? NativeBundle.parse(Data($0.utf8)) } }
        set {
            guard let newValue else { secrets.write("nativeBundle", nil); return }
            let object: [String: Any] = ["address": newValue.address,
                                         "profile": (try? JSONSerialization.jsonObject(with: newValue.profile)) ?? [:]]
            let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
            secrets.write("nativeBundle", String(decoding: data, as: UTF8.self))
        }
    }

    /// Set up once a connection has worked; until then the app opens on Connect.
    var configured: Bool { defaults.bool(forKey: "configured") }

    /// The latest price for each market, from `/state`, snapshots and ticks.
    @Published private(set) var quotes: [String: CoreTick] = [:]

    /// This build's markets under the connected broker's names.
    var markets: Markets {
        brand.symbols.isEmpty ? .all : BrandSymbols.markets(broker: state.map { Array($0.specs.keys) } ?? [], allowed: brand.symbols)
    }

    // MARK: - connecting

    func connect() async {
        guard !connecting else { return }
        connecting = true
        lastError = nil
        defer { connecting = false }
        stopPolling()
        do {
            let next: DeskClient
            switch mode {
            case .desk:
                guard let url = DeskClient.deskURL(deskURL) else { throw ConnectionProblem("Enter the desk URL and pairing token") }
                guard !deskToken.isEmpty else { throw ConnectionProblem("Enter the desk URL and pairing token") }
                if localEngineRunning { await stopLocalEngine() }
                next = DeskClient(baseURL: url, token: deskToken)
                // /state, not /health: /health answers without the token, and a
                // wrong token must fail here rather than on every page after.
                _ = try await next.state()
            case .inApp:
                // A second start hands back the engine already running, on
                // its old connection: stop it so the chosen one is used.
                if localEngineRunning { await stopLocalEngine() }
                next = try await startLocalEngine()
            }
            client = next
            defaults.set(true, forKey: "configured")
            await refresh()
            await refreshSignals()
            startPolling()
        } catch {
            lastError = describe(error)
            connected = false
        }
    }

    func disconnect() async {
        stopPolling()
        if localEngineRunning { await stopLocalEngine() }
        client = nil
        state = nil
        quotes = [:]
        signals = SignalsState()
        signalsLoaded = nil
        connected = false
        defaults.set(false, forKey: "configured")
    }

    func refresh() async {
        guard let client else { return }
        do {
            let fresh = try await client.state()
            state = fresh
            quotes = mergedQuotes(quotes, with: Array(fresh.quotes.values))
            connected = true
        } catch {
            connected = false
            lastError = describe(error)
        }
    }

    /// Live updates: the engine's `/events` stream, reconnecting with a
    /// back-off from 1 to 15 seconds. `/state` is still read every 15 seconds,
    /// because snapshots do not carry the engine block (armed, broker link,
    /// unconfirmed commands). An engine without `/events` is polled instead.
    private func startPolling() {
        poller = Task { [weak self] in
            var backoff: UInt64 = 1
            while !Task.isCancelled {
                guard let self, let client = self.client else { return }
                do {
                    for try await event in client.events() {
                        guard !Task.isCancelled, self.client === client else { return }
                        self.handle(event)
                        backoff = 1
                    }
                } catch let e as DeskError where e.status == 404 {
                    await self.pollWithoutStream()
                    return
                } catch {
                    if Task.isCancelled { return }
                    self.connected = false
                    self.lastError = self.describe(error)
                }
                if Task.isCancelled { return }
                try? await Task.sleep(nanoseconds: backoff * 1_000_000_000)
                backoff = min(backoff * 2, 15)
                await self.refresh()
            }
        }
        backstop = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 15_000_000_000)
                guard let self, !Task.isCancelled else { return }
                await self.refresh()
            }
        }
    }

    /// For an engine that predates `/events`: `/state` every two seconds.
    private func pollWithoutStream() async {
        while !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if Task.isCancelled { return }
            await refresh()
        }
    }

    private var backstop: Task<Void, Never>?
    private var pendingTicks: [CoreTick] = []
    private var ticksScheduled = false
    private var refreshScheduled = false

    private func handle(_ event: DeskEvent) {
        let decoder = DeskClient.decoder
        switch event.type {
        case "snapshot":
            guard let snap = try? decoder.decode(CoreState.self, from: event.data) else { return }
            let next = state.map { $0.applying(snapshot: snap) } ?? snap
            state = next
            quotes = mergedQuotes(quotes, with: Array(next.quotes.values))
            connected = true
            // The first snapshot of a new stream arrives before any /state
            // carrying the engine block: read it once.
            if state?.engine.engineId.isEmpty ?? true { scheduleRefresh() }
        case "tick":
            guard let tick = try? decoder.decode(CoreTick.self, from: event.data) else { return }
            connected = true
            pendingTicks.append(tick)
            // Prices arrive several times a second; the screens redraw at most
            // about twice a second.
            if !ticksScheduled {
                ticksScheduled = true
                Task { [weak self] in
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    guard let self else { return }
                    self.quotes = mergedQuotes(self.quotes, with: self.pendingTicks)
                    self.pendingTicks = []
                    self.ticksScheduled = false
                }
            }
        case "mutation", "lease", "transport", "warning", "position_opened", "position_closed":
            scheduleRefresh()
        case "signal_queued", "signal_placed", "signal_managed", "signal_withdrawn":
            Task { await refreshSignals() }
        case "news_released":
            receiveNewsRelease(event.data)
        default:
            break
        }
    }

    private func receiveNewsRelease(_ data: Data) {
        guard defaults.bool(forKey: NewsReleaseAlerts.enabledKey), let client, let state, state.login > 0,
              let accountMode = state.accountMode, !accountMode.isEmpty,
              let release = try? JSONDecoder().decode(NewsRelease.self, from: data),
              let content = release.notification(minimum: NewsReleaseAlerts.importance) else { return }
        let login = state.login, server = state.server
        let id = release.identifier(brand: brand.id, login: login, server: server, mode: accountMode,
                                    day: Int64(Date().timeIntervalSince1970 / 86400))
        Task { [weak self] in
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            guard let self, self.client === client, self.state?.login == login, self.state?.server == server,
                  self.state?.accountMode == accountMode, self.defaults.bool(forKey: NewsReleaseAlerts.enabledKey),
                  release.notification(minimum: NewsReleaseAlerts.importance) != nil,
                  [.authorized, .provisional, .ephemeral].contains(settings.authorizationStatus) else { return }
            do { try await NewsReleaseAlerts.deliver(id: id, title: content.title, body: content.body) }
            catch { self.newsAlertProblem = "The news release alert could not be shown. Check notification settings." }
        }
    }

    func setNewsAlertPreferences(enabled: Bool, importance: String) async {
        do {
            let preferences = try await NewsReleaseAlerts.setPreferences(enabled: enabled, importance: importance)
            newsAlertProblem = enabled && preferences["enabled"] as? Bool != true
                ? "Allow notifications for this app in iOS Settings to receive release alerts." : nil
        } catch { newsAlertProblem = "Notification permission could not be checked. Try again." }
    }

    /// One `/state` read for a burst of events.
    private func scheduleRefresh() {
        guard !refreshScheduled else { return }
        refreshScheduled = true
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            guard let self else { return }
            self.refreshScheduled = false
            await self.refresh()
        }
    }

    private func stopPolling() {
        poller?.cancel()
        poller = nil
        backstop?.cancel()
        backstop = nil
    }

    // MARK: - the in-app engine

    private func startLocalEngine() async throws -> DeskClient {
        // Exactly the connection the owner chose; an unknown or unavailable
        // choice is an error, never another connection in its place.
        guard let kind = BrokerKind.saved(brokerKind, bridgeAllowed: brand.supportsTerminalBridge) else {
            throw ConnectionProblem("Choose how this phone reaches the broker: Native MT5 or MT5 web terminal")
        }
        let login = Int64(mtLogin.trimmingCharacters(in: .whitespaces)) ?? 0
        // One ledger per connection and account, as on Android: an engine on
        // one mode never reads another mode's records.
        let identity: String
        switch kind {
        case .bridge: identity = "bridge\u{0}\(bridgeURL)\u{0}\(mtServer)\u{0}\(mtLogin)"
        case .webterm: identity = "WEBTERM\u{0}\(mtServer)\u{0}\(mtLogin)"
        case .native: identity = "NATIVE\u{0}\(mtServer)\u{0}\(mtLogin)"
        }
        let key = SHA256.hash(data: Data(identity.utf8)).map { String(format: "%02x", $0) }.joined()
        let dir = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("gd-core/\(key)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let link: BrokerLink
        switch kind {
        case .bridge:
            link = .bridge(url: bridgeURL, token: bridgeToken)
        case .webterm:
            link = .webTerminal(login: login, server: mtServer, password: mtPassword)
        case .native:
            guard let bundle = nativeBundle else {
                throw ConnectionProblem("Native MT5 needs this account's connection profile. Use the account on this phone from your hub account, or choose MT5 web terminal.")
            }
            guard bundle.login == login, bundle.server == mtServer.trimmingCharacters(in: .whitespaces) else {
                throw ConnectionProblem("The connection profile is for \(bundle.login) on \(bundle.server), not this login and server")
            }
            let profile = dir.appendingPathComponent("native-profile.json")
            try bundle.profile.write(to: profile, options: [.atomic, .completeFileProtection])
            link = .native(address: bundle.address, login: login, server: bundle.server, password: mtPassword,
                           clientBuild: bundle.clientBuild, profilePath: profile.path)
        }
        // A fresh token each launch: only this process can reach the engine.
        let token = UUID().uuidString + UUID().uuidString
        let config = try inAppHostConfig(engineId: "ios-\(installationId.prefix(8))", token: token, dataDir: dir.path, link: link)
        let port = try await LocalEngine.start(config: config)
        localEngineRunning = true
        return DeskClient(baseURL: URL(string: "http://127.0.0.1:\(port)")!, token: token)
    }

    private func stopLocalEngine() async {
        LocalEngine.pauseEntries()
        await LocalEngine.stop()
        localEngineRunning = false
    }

    private var installationId: String {
        if let id = defaults.string(forKey: "installationId") { return id }
        let id = UUID().uuidString.lowercased()
        defaults.set(id, forKey: "installationId")
        return id
    }

    // MARK: - lifecycle

    /// Leaving the foreground: a desk connection just stops polling; an in-app
    /// engine refuses new broker writes at once and stops before iOS suspends
    /// the app, because nothing would supervise its trades while suspended.
    func enteredBackground() {
        stopPolling()
        guard localEngineRunning else { return }
        LocalEngine.pauseEntries()
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "gd-core stop") { [weak self] in
            Task { @MainActor in self?.endBackgroundTask() }
        }
        Task {
            await stopLocalEngine()
            client = nil
            connected = false
            endBackgroundTask()
        }
    }

    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    func becameActive() async {
        guard configured else { return }
        if client == nil || mode == .inApp && !localEngineRunning {
            await connect()
        } else {
            await refresh()
            if poller == nil { startPolling() }
        }
    }

    // MARK: - engine actions

    func arm(_ ack: ArmAck) async -> Bool {
        guard let client else { return false }
        do {
            _ = try await client.arm(ack)
            await refresh()
            return true
        } catch {
            lastError = describe(error)
            return false
        }
    }

    func disarm() async {
        guard let client else { return }
        do {
            _ = try await client.disarm()
            await refresh()
        } catch {
            lastError = describe(error)
        }
    }

    // MARK: - signals

    /// Reads `/signals` quietly: an engine without signals shows every trade
    /// as the owner's own, and the pages say when the list did not load.
    func refreshSignals() async {
        guard let client else { return }
        do {
            signals = try await client.signals()
            signalsLoaded = true
        } catch {
            signalsLoaded = false
        }
    }

    /// Place or decline a waiting signal. Returns the problem, or nil when the engine took it.
    func decide(_ id: String, place: Bool) async -> String? {
        guard let client else { return "Not connected to the engine." }
        do {
            if place { try await client.approveSignal(id) } else { try await client.rejectSignal(id) }
            await refreshSignals()
            await refresh()
            return nil
        } catch {
            await refreshSignals()
            return describe(error)
        }
    }

    /// Off, Ask me or Auto for one channel. Returns the problem, or nil.
    func setChannelMode(_ channelId: Int64, _ mode: ChannelMode) async -> String? {
        guard let client else { return "Not connected to the engine." }
        do {
            try await client.setChannelMode(channelId, mode)
            await refreshSignals()
            return nil
        } catch {
            return describe(error)
        }
    }

    func describe(_ error: Error) -> String {
        if let e = error as? LocalizedError, let d = e.errorDescription { return d }
        if let e = error as? URLError {
            switch e.code {
            case .cannotConnectToHost, .timedOut, .cannotFindHost, .networkConnectionLost, .notConnectedToInternet:
                return "Cannot reach the desk. Check that this phone is on Tailscale and the desk is running."
            default: return e.localizedDescription
            }
        }
        return error.localizedDescription
    }
}
