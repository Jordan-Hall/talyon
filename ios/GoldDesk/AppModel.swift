import Combine
import CryptoKit
import DeskKit
import Foundation
#if os(iOS)
import UIKit
#endif
import UserNotifications

/// The app's one session: the accounts this phone knows, the engine an MT5
/// account runs on, and the paper account when one is in use. Every screen
/// reads `state`, `quotes` and `connected` for the account in use, whichever
/// kind it is.
@MainActor
final class AppModel: ObservableObject {
    let brand: Brand
    private let secrets: SecretStore
    let defaults = UserDefaults.standard
    /// The brand sign-in: paper accounts and broker lookups go through it.
    weak var hub: HubModel?

    @Published private(set) var client: DeskClient?
    @Published private(set) var engineState: CoreState?
    /// True while `/state` answers; false shows the last values as stale.
    @Published private(set) var engineConnected = false
    @Published private(set) var connecting = false
    @Published var lastError: String?
    @Published private(set) var loginFailure: LoginFailure?
    @Published var newsAlertProblem: String?
    /// Said once when this device was disarmed for another.
    @Published var deskNote: String?
    var leaseHeld: LeaseAccount?
    var leaseKeeper: Task<Void, Never>?
    private var flowKeeper: Task<Void, Never>?
    /// The in-app engine's lifecycle, for its settings page.
    @Published private(set) var localEngineRunning = false { didSet { Device.engineRuns(localEngineRunning) } }
    /// What is waiting, the signal trades that are open, and each channel's
    /// mode and rules. Trades reads it for the desk line, Signals for the rest.
    @Published private(set) var signals = SignalsState()
    /// Nil until `/signals` has been asked; false when it failed.
    @Published private(set) var signalsLoaded: Bool?
    /// The MT5 account's own rules, read when they are needed and when they change.
    @Published var rulebook: Rulebook?
    @Published private(set) var engineQuotes: [String: CoreTick] = [:]

    // Paper (AppModel+Paper.swift).
    @Published var paper: [PaperAccount] = []
    @Published var paperQuotes: [PaperQuote] = []
    @Published var paperLoaded = false
    @Published var paperConnected = false
    @Published var paperError: String?
    /// Said once when a rule about holding closed a paper trade.
    @Published var paperNote: String?
    var paperState: CoreState?
    var paperPoller: Task<Void, Never>?
    var paperBook: (id: String, book: PaperRulebook, at: Date)?
    var paperClosing: Set<Int64> = []

    private var poller: Task<Void, Never>?
    /// Goes up whenever a connection starts or ends, so an older one still
    /// under way knows it is no longer wanted.
    private var turn = 0

    // Saved connection settings. Secrets are in the Keychain only.
    /// `.inApp`: MT5 on this phone. `.desk`: paired with the owner's own computer.
    @Published private(set) var mode: ConnectionMode { didSet { defaults.set(mode.rawValue, forKey: "mode") } }
    @Published private(set) var deskURL: String { didSet { defaults.set(deskURL, forKey: "deskURL") } }
    /// MT5 accounts this phone can sign in to.
    @Published private(set) var saved: [SavedMt5] { didSet { store(saved, "savedMt5") } }
    /// The MT5 account the in-app engine runs, or ran last.
    @Published private(set) var current: SavedMt5? { didSet { store(current, "currentMt5") } }
    /// The paper account in use; nil while the MT5 account is.
    @Published private(set) var paperId: String? { didSet { defaults.set(paperId, forKey: "paperInUse") } }
    /// Logins the broker refused. Not tried again until the trader does.
    @Published private(set) var refused: Set<String> { didSet { store(refused, "refusedLogins") } }
    /// An account an older version reached another way; it signs in once more.
    @Published private(set) var needsSignIn: SavedMt5? { didSet { store(needsSignIn, "needsSignIn") } }

    init(brand: Brand, secrets: SecretStore) {
        self.brand = brand
        self.secrets = secrets
        // `self` cannot be read until every stored property is set.
        let d = UserDefaults.standard
        func read<T: Decodable>(_ type: T.Type, _ key: String) -> T? {
            d.data(forKey: key).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        mode = ConnectionMode(rawValue: d.string(forKey: "mode") ?? "")
            // Before there was a choice to save, a working connection was always the owner's computer.
            ?? (d.bool(forKey: "configured") ? .desk : .inApp)
        deskURL = d.string(forKey: "deskURL") ?? brand.defaultDeskURL
        saved = read([SavedMt5].self, "savedMt5") ?? []
        current = read(SavedMt5.self, "currentMt5")
        paperId = d.string(forKey: "paperInUse")
        refused = read(Set<String>.self, "refusedLogins") ?? []
        needsSignIn = read(SavedMt5.self, "needsSignIn")
    }

    private func store<T: Encodable>(_ value: T?, _ key: String) {
        guard let value else { defaults.removeObject(forKey: key); return }
        defaults.set(try? JSONEncoder().encode(value), forKey: key)
    }

    // MARK: - the account in use

    var onPaper: Bool { paperId != nil }
    var state: CoreState? { onPaper ? paperState : engineState }
    var connected: Bool { onPaper ? paperConnected : engineConnected }
    var quotes: [String: CoreTick] { onPaper ? paperState?.quotes ?? [:] : engineQuotes }
    var paperAccount: PaperAccount? { paperId.flatMap { id in paper.first { String($0.id) == id } } }
    /// Which account an order drawn now is for.
    var account: AccountKey? {
        if let paperId { return .paper(id: paperId) }
        guard let s = engineState, s.login > 0 else { return nil }
        return .mt5(login: s.login, server: s.server)
    }
    var accountName: String {
        if onPaper { return paperAccount?.name ?? "Paper account" }
        if let s = engineState, s.login > 0 { return "MT5 \(s.login)" }
        if mode == .inApp, let current { return "MT5 \(current.login)" }
        return "No account"
    }
    /// An MT5 account or the owner's computer is set up on this phone.
    var hasMt5: Bool { mode == .desk ? configured : current != nil }
    var hasAccount: Bool { onPaper || hasMt5 }

    var configured: Bool { defaults.bool(forKey: "configured") }

    // MARK: - secrets

    var deskToken: String { secrets.read("deskToken") ?? "" }

    private func bundle(_ id: String) -> NativeBundle? {
        secrets.read("nativeBundle:\(id)").flatMap { try? NativeBundle.parse(Data($0.utf8)) }
    }
    private func keep(_ bundle: NativeBundle, password: String, for account: SavedMt5) {
        let object: [String: Any] = ["address": bundle.address, "profile": (try? JSONSerialization.jsonObject(with: bundle.profile)) ?? [String: Any]()]
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        secrets.write("nativeBundle:\(account.id)", String(decoding: data, as: UTF8.self))
        secrets.write("mtPassword:\(account.id)", password)
    }

    /// Moves what an older version saved for its one account to where each
    /// account has its own. Nothing old is deleted until the new copy reads back.
    private func moveOldAccount() {
        guard let kind = defaults.string(forKey: "brokerKind"), !kind.isEmpty else { return }
        let login = Int64((defaults.string(forKey: "mtLogin") ?? "").trimmingCharacters(in: .whitespaces)) ?? 0
        let server = (defaults.string(forKey: "mtServer") ?? "").trimmingCharacters(in: .whitespaces)
        if login > 0, !server.isEmpty {
            let account = SavedMt5(login: login, server: server)
            if kind == BrokerKind.native.rawValue {
                // Unreadable while the phone is locked: try again next time.
                guard let old = secrets.read("nativeBundle"), let password = secrets.read("mtPassword") else {
                    if mode == .inApp && configured { needsSignIn = account }
                    return
                }
                guard let profile = try? NativeBundle.parse(Data(old.utf8)), profile.login == login else { needsSignIn = account; forgetOld(); return }
                keep(profile, password: password, for: account)
                guard secrets.read("mtPassword:\(account.id)") == password, bundle(account.id) != nil else { return }
                if !saved.contains(where: { $0.id == account.id }) { saved.append(account) }
                if current == nil { current = account }
                if needsSignIn?.id == account.id { needsSignIn = nil }
            } else if mode == .inApp {
                needsSignIn = account
            }
        }
        forgetOld()
    }
    private func forgetOld() {
        for key in ["nativeBundle", "mtPassword", "bridgeToken"] { secrets.write(key, nil) }
        for key in ["brokerKind", "mtLogin", "mtServer", "bridgeURL"] { defaults.removeObject(forKey: key) }
    }

    /// This build's markets under the names of the account in use.
    var markets: Markets {
        brand.symbols.isEmpty ? .all : BrandSymbols.markets(broker: state.map { Array($0.specs.keys) } ?? [], allowed: brand.symbols)
    }

    // MARK: - connecting

    /// Connects the MT5 account in use. `byHand` is false at launch and on
    /// coming back to the app: a refused login is then left alone.
    func connect(byHand: Bool = true) async {
        guard !connecting else { return }
        if mode == .inApp && current == nil { return }
        connecting = true
        lastError = nil
        loginFailure = nil
        turn += 1
        let mine = turn
        defer { connecting = false }
        stopPolling()
        do {
            switch mode {
            case .desk:
                guard let url = DeskClient.deskURL(deskURL), !deskToken.isEmpty else { throw ConnectionProblem("Enter the computer\u{2019}s address and pairing token.") }
                if localEngineRunning { await stopLocalEngine() }
                let next = DeskClient(baseURL: url, token: deskToken)
                // /state, not /health: /health answers without the token, and a
                // wrong token must fail here rather than on every page after.
                engineState = try await next.state()
                guard turn == mine else { return }
                client = next
            case .inApp:
                guard let account = current else { return }
                if refused.contains(account.id) && !byHand { throw LoginFailure.refused }
                guard let profile = bundle(account.id), let password = secrets.read("mtPassword:\(account.id)") else {
                    throw ConnectionProblem("Enter the password for MT5 \(account.login) again on Accounts.")
                }
                refused.remove(account.id)
                try await open(account, profile: profile, password: password, mine: mine)
            }
            await started(mine)
        } catch is CancellationError {
            return
        } catch {
            guard turn == mine else { return }
            await failed(error)
        }
    }

    private func started(_ mine: Int) async {
        guard turn == mine else { return }
        defaults.set(true, forKey: "configured")
        rulebook = nil
        await refresh()
        await refreshSignals()
        await readRulebook()
        guard turn == mine, poller == nil else { return }
        startPolling()
    }

    private func failed(_ error: Error) async {
        loginFailure = error as? LoginFailure
        lastError = describe(error)
        engineConnected = false
        if loginFailure == .refused, let account = current, mode == .inApp { await stopRefused(account) }
        // Anything else may pass: the engine keeps trying and says so.
        else if client != nil && poller == nil { startPolling() }
    }

    /// A refused login is not tried again: a few more could lock the account.
    private func stopRefused(_ account: SavedMt5) async {
        refused.insert(account.id)
        turn += 1
        stopPolling()
        if localEngineRunning { await stopLocalEngine() }
        client = nil
        engineConnected = false
        loginFailure = .refused
        lastError = describe(LoginFailure.refused)
    }

    /// Starts this phone's engine on one account and waits for the broker's answer.
    private func open(_ account: SavedMt5, profile: NativeBundle, password: String, mine: Int) async throws {
        // A second start hands back the engine already running, on its old
        // account: stop it so the chosen one is used.
        if localEngineRunning { await stopLocalEngine() }
        client = nil
        engineState = nil
        engineQuotes = [:]
        let next = try await startLocalEngine(account, profile: profile, password: password)
        guard turn == mine else { await stopLocalEngine(); throw CancellationError() }
        client = next
        let began = Date()
        while true {
            let seen = try? await next.state()
            guard turn == mine else { throw CancellationError() }
            if let seen { engineState = seen }
            switch LoginWatch.look(seen, login: account.login, server: account.server, after: Date().timeIntervalSince(began)) {
            case .ready: return
            case let .failed(why): throw why
            case .waiting: try await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
    }

    /// Signs in to an MT5 account for the first time, or again with a new
    /// password. Nil when it is connected. On a failure the account used
    /// before comes back.
    func addMt5(login text: String, server typed: String, broker: String, password: String) async -> LoginFailure? {
        let server = typed.trimmingCharacters(in: .whitespaces)
        guard let login = Int64(text.trimmingCharacters(in: .whitespaces)), login > 0 else { return .other("Enter the account number, digits only.") }
        guard !server.isEmpty else { return .other("Pick your broker\u{2019}s server.") }
        guard !password.isEmpty else { return .other("Enter this account\u{2019}s MT5 password.") }
        guard let hub, hub.signedIn else { return .other("Sign in to \(hub?.brandName ?? brand.name) first. It holds the list of brokers.") }
        guard !connecting else { return .other("Another account is still connecting. Try again in a moment.") }
        connecting = true
        lastError = nil
        loginFailure = nil
        var account = SavedMt5(login: login, server: server)
        let profile: NativeBundle
        do {
            let known = try await hub.account(login: login, server: server, broker: broker)
            profile = try await hub.nativeBundle(for: known)
            account.server = profile.server
        } catch {
            connecting = false
            if let e = error as? HubError, e.status == 404 { return .unknownServer(server: server) }
            return .other(describe(error))
        }
        let before = (mode: mode, current: current, paper: paperId)
        turn += 1
        let mine = turn
        stopPolling()
        do {
            mode = .inApp
            current = account
            try await open(account, profile: profile, password: password, mine: mine)
            keep(profile, password: password, for: account)
            saved = saved.filter { $0.id != account.id } + [account]
            refused.remove(account.id)
            if needsSignIn?.id == account.id { needsSignIn = nil }
            choosePaper(nil)
            await started(mine)
            connecting = false
            return nil
        } catch {
            connecting = false
            let why: LoginFailure = error is CancellationError ? .other("The app was closed before the broker answered. Try again.")
                : (error as? LoginFailure) ?? .other(describe(error))
            guard turn == mine else {
                mode = before.mode
                current = before.current
                // Already back in the app: the one used before was waiting for this to end.
                if hasMt5, Device.isActive { Task { await connect(byHand: false) } }
                return why
            }
            stopPolling()
            if localEngineRunning { await stopLocalEngine() }
            client = nil
            engineState = nil
            engineConnected = false
            if saved.contains(where: { $0.id == account.id }), why == .refused { refused.insert(account.id) }
            mode = before.mode
            current = before.current
            // The same account with a wrong new password stays off; another one comes back.
            if hasMt5, before.current?.id != account.id || before.mode == .desk { Task { await connect(byHand: false) } }
            return why
        }
    }

    /// Goes over to another account. An MT5 account already connected keeps
    /// its connection while a paper account is looked at.
    func use(_ key: AccountKey) async {
        switch key {
        case let .paper(id):
            choosePaper(id)
            await refreshPaper()
        case let .mt5(login, server):
            choosePaper(nil)
            let id = SavedMt5.id(login, server)
            if let s = engineState, client != nil, SavedMt5.id(s.login, s.server) == id { return }
            guard let account = saved.first(where: { $0.id == id }) else { return }
            mode = .inApp
            current = account
            await connect()
        }
    }

    func choosePaper(_ id: String?) {
        guard paperId != id else { return }
        paperId = id
        paperBook = nil
        paperNote = nil
        buildPaperState()
        if id == nil { stopPaper() } else { startPaper() }
    }

    /// Forgets an MT5 account on this phone. Its trades stay at the broker.
    func forget(_ account: SavedMt5) async {
        if mode == .inApp && current?.id == account.id { await disconnect(); current = nil }
        saved.removeAll { $0.id == account.id }
        refused.remove(account.id)
        secrets.write("nativeBundle:\(account.id)", nil)
        secrets.write("mtPassword:\(account.id)", nil)
    }

    /// Pairs with the owner's own computer, which then runs the engine.
    /// Returns the problem; the account used before then comes back.
    func pairDesk(url: String, token: String) async -> String? {
        let token = token.trimmingCharacters(in: .whitespacesAndNewlines)
        if !token.isEmpty { secrets.write("deskToken", token) }
        choosePaper(nil)
        await disconnect()
        deskURL = url
        mode = .desk
        await connect()
        if configured { return nil }
        let why = lastError ?? "Your computer did not answer."
        mode = .inApp
        if current != nil { await connect(byHand: false) }
        return why
    }
    func leaveDesk() async {
        await disconnect()
        secrets.write("deskToken", nil)
        mode = .inApp
        if current != nil { await connect() }
    }

    func disconnect() async {
        turn += 1
        stopPolling()
        if localEngineRunning { await stopLocalEngine() }
        client = nil
        engineState = nil
        engineQuotes = [:]
        rulebook = nil
        signals = SignalsState()
        signalsLoaded = nil
        engineConnected = false
        lastError = nil
        loginFailure = nil
        defaults.set(false, forKey: "configured")
    }

    /// Reads the account in use again.
    func refresh() async {
        if onPaper { await refreshPaper() }
        await refreshEngine()
    }

    func refreshEngine() async {
        guard let client else { return }
        do {
            let fresh = try await client.state()
            guard self.client === client else { return }
            engineState = fresh
            engineQuotes = mergedQuotes(engineQuotes, with: Array(fresh.quotes.values))
            engineConnected = true
            if fresh.engine.transportUp { lastError = nil; loginFailure = nil }
            // The password was changed, or the broker closed the account, while connected.
            if mode == .inApp, !fresh.engine.transportUp, let current, let said = fresh.engine.brokerError, !said.isEmpty,
               LoginFailure.of(said, server: current.server) == .refused {
                await stopRefused(current)
            }
        } catch {
            guard self.client === client else { return }
            engineConnected = false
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
                    self.engineConnected = false
                    self.lastError = self.describe(error)
                }
                if Task.isCancelled { return }
                try? await Task.sleep(nanoseconds: backoff * 1_000_000_000)
                backoff = min(backoff * 2, 15)
                await self.refreshEngine()
            }
        }
        backstop = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 15_000_000_000)
                guard let self, !Task.isCancelled else { return }
                await self.refreshEngine()
            }
        }
    }

    /// For an engine that predates `/events`: `/state` every two seconds.
    private func pollWithoutStream() async {
        while !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if Task.isCancelled { return }
            await refreshEngine()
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
            let next = engineState.map { $0.applying(snapshot: snap) } ?? snap
            engineState = next
            engineQuotes = mergedQuotes(engineQuotes, with: Array(next.quotes.values))
            engineConnected = true
            // The first snapshot of a new stream arrives before any /state
            // carrying the engine block: read it once.
            if engineState?.engine.engineId.isEmpty ?? true { scheduleRefresh() }
        case "tick":
            guard let tick = try? decoder.decode(CoreTick.self, from: event.data) else { return }
            engineConnected = true
            pendingTicks.append(tick)
            // Prices arrive several times a second; the screens redraw at most
            // about twice a second.
            if !ticksScheduled {
                ticksScheduled = true
                Task { [weak self] in
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    guard let self else { return }
                    self.engineQuotes = mergedQuotes(self.engineQuotes, with: self.pendingTicks)
                    self.pendingTicks = []
                    self.ticksScheduled = false
                }
            }
        case "mutation", "lease", "transport", "warning", "position_opened", "position_closed":
            scheduleRefresh()
        case "signal_queued", "signal_placed", "signal_managed", "signal_withdrawn":
            Task { await refreshSignals() }
        case "rulebook":
            Task { await readRulebook() }
        case "news_released":
            receiveNewsRelease(event.data)
        case "smart_alert":
            receiveSmartAlert(event.data)
        default:
            break
        }
    }

    /// Tells the trader, and pauses an alert that was for once, so it does not
    /// fire again after the engine restarts.
    private func receiveSmartAlert(_ data: Data) {
        guard let fired = SmartAlert.Fired.parse(data), let client else { return }
        let digits = engineState?.specs[fired.symbol]?.digits ?? 2
        Task { [weak self] in
            let set = (try? await client.smartAlerts())?.first { $0.id == fired.id }
            let words = set?.words(digits: digits) ?? marketName(fired.symbol)
            await SmartAlertNotice.tell(id: "\(fired.id)-\(fired.at)", title: words, body: "Now at \(Format.price(fired.price, digits: digits)).")
            guard let self, self.client === client, let alert = set, alert.once, !alert.paused else { return }
            try? await client.saveSmartAlert(alert, paused: true)
        }
    }

    private func receiveNewsRelease(_ data: Data) {
        guard defaults.bool(forKey: NewsReleaseAlerts.enabledKey), let client, let state = engineState, state.login > 0,
              let accountMode = state.accountMode, !accountMode.isEmpty,
              let release = try? JSONDecoder().decode(NewsRelease.self, from: data),
              let content = release.notification(minimum: NewsReleaseAlerts.importance) else { return }
        let login = state.login, server = state.server
        let id = release.identifier(brand: brand.id, login: login, server: server, mode: accountMode,
                                    day: Int64(Date().timeIntervalSince1970 / 86400))
        Task { [weak self] in
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            guard let self, self.client === client, self.engineState?.login == login, self.engineState?.server == server,
                  self.engineState?.accountMode == accountMode, self.defaults.bool(forKey: NewsReleaseAlerts.enabledKey),
                  release.notification(minimum: NewsReleaseAlerts.importance) != nil,
                  settings.authorizationStatus.allowsAlerts else { return }
            do { try await NewsReleaseAlerts.deliver(id: id, title: content.title, body: content.body) }
            catch { self.newsAlertProblem = "The news release alert could not be shown. Check notification settings." }
        }
    }

    func setNewsAlertPreferences(enabled: Bool, importance: String) async {
        do {
            let preferences = try await NewsReleaseAlerts.setPreferences(enabled: enabled, importance: importance)
            newsAlertProblem = enabled && preferences["enabled"] as? Bool != true
                ? "Allow notifications for this app in \(Device.notificationSettings) to receive release alerts." : nil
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
            await self.refreshEngine()
        }
    }

    private func stopPolling() {
        poller?.cancel()
        poller = nil
        backstop?.cancel()
        backstop = nil
    }

    // MARK: - the in-app engine

    private func startLocalEngine(_ account: SavedMt5, profile bundle: NativeBundle, password: String) async throws -> DeskClient {
        guard bundle.login == account.login, SavedMt5.id(bundle.login, bundle.server) == account.id else {
            throw ConnectionProblem("The connection details are for \(bundle.login) on \(bundle.server), not this account.")
        }
        // One ledger per account, as on Android: an engine on one account
        // never reads another's records.
        let identity = "NATIVE\u{0}\(account.server)\u{0}\(account.login)"
        let key = SHA256.hash(data: Data(identity.utf8)).map { String(format: "%02x", $0) }.joined()
        let dir = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("gd-core/\(key)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let profile = dir.appendingPathComponent("native-profile.json")
        try Device.writePrivate(bundle.profile, to: profile)
        let link = BrokerLink.native(address: bundle.address, login: account.login, server: bundle.server, password: password,
                                     clientBuild: bundle.clientBuild, profilePath: profile.path)
        // A fresh token each launch: only this process can reach the engine.
        let token = UUID().uuidString + UUID().uuidString
        let config = try inAppHostConfig(engineId: "\(Device.engineName)-\(installationId.prefix(8))", token: token, dataDir: dir.path, link: link)
        let port = try await LocalEngine.start(config: config)
        localEngineRunning = true
        startLease()
        let engine = DeskClient(baseURL: URL(string: "http://127.0.0.1:\(port)")!, token: token)
        startFlow(engine)
        return engine
    }

    /// Live order flow for the strategies that check it, while this app's own engine runs.
    private func startFlow(_ engine: DeskClient) {
        flowKeeper?.cancel()
        flowKeeper = Task { [weak self] in
            let relay = LiveFlowRelay()
            while !Task.isCancelled {
                guard let hub = self.map({ $0.hub?.signedIn == true ? $0.hub?.client : nil }) else { return }
                await relay.tick(hub: hub, engine: engine)
                try? await Task.sleep(nanoseconds: UInt64(LiveFlowRelay.seconds * 1_000_000_000))
            }
        }
    }

    private func stopLocalEngine() async {
        endLease()
        flowKeeper?.cancel()
        flowKeeper = nil
        LocalEngine.pauseEntries()
        await LocalEngine.stop()
        localEngineRunning = false
    }

    var installationId: String {
        if let id = defaults.string(forKey: "installationId") { return id }
        let id = UUID().uuidString.lowercased()
        defaults.set(id, forKey: "installationId")
        return id
    }

    // MARK: - lifecycle

    #if os(macOS)
    /// Quitting: nothing would supervise the engine's trades, so it disarms and stops first.
    func quit() async {
        turn += 1
        stopPolling()
        stopPaper()
        await stopLocalEngine()
        client = nil
        engineConnected = false
    }
    #else
    /// Leaving the foreground: a desk connection just stops polling; an in-app
    /// engine refuses new broker writes at once and stops before iOS suspends
    /// the app, because nothing would supervise its trades while suspended.
    func enteredBackground() {
        turn += 1
        stopPolling()
        stopPaper()
        guard localEngineRunning else { return }
        LocalEngine.pauseEntries()
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "gd-core stop") { [weak self] in
            Task { @MainActor in self?.endBackgroundTask() }
        }
        Task {
            await stopLocalEngine()
            client = nil
            engineConnected = false
            endBackgroundTask()
        }
    }

    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }
    #endif

    func becameActive() async {
        moveOldAccount()
        if onPaper { startPaper() }
        // A connection cut short by leaving the app ends within a second or so.
        for _ in 0..<12 where connecting { try? await Task.sleep(nanoseconds: 250_000_000) }
        guard hasMt5, !connecting else { return }
        if client == nil || mode == .inApp && !localEngineRunning {
            // With a paper account in use the MT5 one waits until it is chosen.
            if !onPaper { await connect(byHand: false) }
        } else {
            await refreshEngine()
            if poller == nil && client != nil { startPolling() }
        }
    }

    /// Reads the MT5 account's own rules. Kept from last time when they cannot be read.
    func readRulebook() async {
        guard let client, let book = try? await client.rulebook(), self.client === client else { return }
        rulebook = book
        // Paper accounts keep these rules too, also when the MT5 account is not connected.
        defaults.set(try? RawJSON.data(book.rules.map(\.rule)), forKey: "mt5Rules")
    }

    // MARK: - engine actions

    func arm(_ ack: ArmAck) async -> Bool {
        guard let client else { return false }
        let lease = await checkLease()
        if let why = lease.refusal { lastError = why; return false }
        guard self.client === client else { return false }
        do {
            _ = try await client.arm(ack)
            await refreshEngine()
            deskNote = lease.warning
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
            await refreshEngine()
        } catch {
            lastError = describe(error)
        }
    }

    /// Closes every trade, cancels every waiting order and disarms. Says what is left.
    func closeEverything() async -> (done: Bool, words: String) {
        guard let client else { return (false, "Not connected to an MT5 account.") }
        do {
            try await client.closeEverything()
            await refresh()
            // The account's own picture can be a moment behind the broker.
            if engineState?.positions.isEmpty == false || engineState?.orders.isEmpty == false {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                await refresh()
            }
            let left = (engineState?.positions.count ?? 0) + (engineState?.orders.count ?? 0)
            return left == 0 ? (true, "Every trade is closed, waiting orders are cancelled and trading is disarmed.")
                : (false, "\(left) still open. Check Trades and close what is left.")
        } catch let e as DeskError where e.isCloseIncomplete {
            // The engine's own words: they name each trade and order still to check.
            let words = TradeWords.problem(e)
            await refresh()
            return (false, words)
        } catch {
            let words = "\(describe(error)) Some trades may have closed. Check Trades before you press it again."
            await refresh()
            return (false, words)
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
        guard let client else { return "Not connected to an MT5 account." }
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
        guard let client else { return "Not connected to an MT5 account." }
        do {
            try await client.setChannelMode(channelId, mode)
            await refreshSignals()
            return nil
        } catch {
            return describe(error)
        }
    }

    func describe(_ error: Error) -> String {
        if let e = error as? HubError { return HubWords.problem(e, brand: hub?.brandName ?? brand.name) }
        if let e = error as? DeskError {
            if e.isUnauthorized && mode == .inApp { return "The connection on \(DeviceWords.this) restarted. Connect again." }
            return TradeWords.problem(e)
        }
        if let e = error as? URLError {
            switch e.code {
            case .cannotConnectToHost, .timedOut, .cannotFindHost, .networkConnectionLost, .notConnectedToInternet:
                return mode == .desk && !onPaper
                    ? "Your computer did not answer. Check that it is on and that \(DeviceWords.this) can reach it."
                    : "No answer. Check \(DeviceWords.this)\u{2019}s internet connection."
            default: return e.localizedDescription
            }
        }
        if let e = error as? LocalizedError, let d = e.errorDescription { return d }
        return error.localizedDescription
    }
}
