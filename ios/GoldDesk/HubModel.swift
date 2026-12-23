import Combine
import DeskKit
import Foundation
#if os(iOS)
import UIKit
#endif
import UserNotifications
import os

/// The app's gd-hub session (docs/HUB.md): the brand's sign-in, the MT5
/// accounts registered with it, and its signals, streamed while the app is
/// in front. With no hub address every hub screen stays hidden and the app
/// is the desk-only app it was.
@MainActor
final class HubModel: ObservableObject {
    let brand: Brand
    private let store = HubKeychainStore()
    private let defaults = UserDefaults.standard
    private let log = Logger(subsystem: "com.talyon.mobile", category: "hub")

    /// The address as saved; `setAddress` changes it.
    @Published private(set) var address: String
    @Published private(set) var client: HubClient?
    /// The brand as the hub tells it: name and logo for the sign-in screen.
    @Published private(set) var hubBrand: HubBrand?
    @Published private(set) var logo: PlatformImage?
    @Published private(set) var signedIn = false {
        didSet { if oldValue != signedIn { reviewSessionId = UUID().uuidString } }
    }
    private(set) var reviewSessionId = UUID().uuidString {
        didSet { NotificationCenter.default.post(name: Notification.Name("DeskHubSessionChanged"), object: self) }
    }
    private var signingOut = false
    @Published private(set) var historyAccess: HubHistoryAccess?
    var historySource: SignalSource? {
        guard signedIn, let session = store.read(), let client else { return nil }
        return SignalSource(kind: "hub", hubId: client.baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")),
                            tenantId: historyAccess?.user.tenantId ?? brand.hubTenant, memberId: session.userId)
    }
    func refreshHistoryAccess() async {
        historyAccess = nil
        guard signedIn, let client, let user = store.read()?.userId else { return }
        do {
            let access = try await client.historyAccess()
            guard signedIn, store.read()?.userId == user, self.client === client else { return }
            historyAccess = access
        } catch { await settle(error) }
    }
    @Published private(set) var email = ""
    @Published private(set) var roleName = ""
    @Published private(set) var permissions = HubPermissions([])
    /// What the brand has switched on for its members.
    @Published private(set) var switches = BrandSwitches()
    /// Which pages this person sees.
    var viewer: Viewer { Viewer(features: signedIn ? switches.on : [], powers: signedIn ? permissions.capabilities : []) }
    @Published private(set) var accounts: [HubAccount] = []
    @Published private(set) var feed = HubSignalFeed()
    /// One line on the stream, for the account page: "Live", "Reconnecting…".
    @Published private(set) var streamLine = "Not connected"
    @Published var lastError: String?
    /// A sign-in waiting for its second step.
    @Published private(set) var challenge: HubChallenge?

    private var auth: HubAuth?
    private var resume = HubResumePoint()
    private var streamTask: Task<Void, Never>?
    private var lastHeard = Date()
    private var heartbeat: TimeInterval = 25
    private var apnsOffered = false

    init(brand: Brand) {
        self.brand = brand
        address = UserDefaults.standard.string(forKey: "hubURL") ?? brand.defaultHubURL
        rebuild()
    }

    /// A usable hub address is set: the hub's screens show.
    var enabled: Bool { client != nil }

    /// The name to use in sentences: the hub's, or the build's before it answers.
    var brandName: String { hubBrand?.name.isEmpty == false ? hubBrand!.name : brand.name }

    // MARK: - address

    /// Save a new address. A different hub is a different session: this
    /// phone's session and resume point for the old one are forgotten.
    func setAddress(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty && HubClient.hubURL(trimmed) == nil {
            return "Enter the address as https://hub.example.com"
        }
        guard trimmed != address else { return nil }
        stopStream()
        store.write(nil)
        defaults.removeObject(forKey: lastIdKey)
        address = trimmed
        defaults.set(trimmed, forKey: "hubURL")
        rebuild()
        Task { await loadBrand() }
        return nil
    }

    private func rebuild() {
        NotificationCenter.default.post(name: Notification.Name("DeskSharingChanged"), object: self)
        hubBrand = nil
        logo = nil
        accounts = []
        feed = HubSignalFeed()
        historyAccess = nil
        switches = BrandSwitches()
        permissions = HubPermissions([])
        guard let url = HubClient.hubURL(address) else {
            client = nil
            auth = nil
            signedIn = false
            return
        }
        let publicClient = HubClient(baseURL: url)
        let auth = HubAuth(store: store) { token in try await publicClient.refresh(token) }
        self.auth = auth
        client = HubClient(baseURL: url, auth: auth)
        let session = store.read()
        signedIn = session != nil
        email = session?.email ?? ""
        resume = HubResumePoint(lastId: (defaults.object(forKey: lastIdKey) as? NSNumber)?.int64Value)
    }

    private let lastIdKey = "hubLastEventId"

    // MARK: - signing in

    func loadBrand() async {
        guard let client else { return }
        do {
            let b = try await client.brand(brand.hubTenant)
            hubBrand = b
            if let path = b.logoURL, let data = try? await client.logo(path: path) { logo = PlatformImage(data: data) }
        } catch {
            lastError = HubWords.problem(error, brand: brand.name)
        }
    }

    /// Returns the problem in words, or nil when signed in.
    func signIn(email: String, password: String) async -> String? {
        guard !signingOut else { return "Sign-out is finishing. Try signing in again in a moment." }
        guard let client, let auth else { return "Set the server address first." }
        let expectedSession = reviewSessionId
        do {
            switch try await client.login(tenant: brand.hubTenant, email: email, password: password, device: deviceLabel) {
            case .done(let tokens):
                try await accept(tokens, auth: auth, client: client, expectedSession: expectedSession)
            case .needsCode(let c):
                guard reviewSessionId == expectedSession, !signingOut, self.client === client else { return "The sign-in changed. Start again." }
                challenge = c
                if c.methods.first == "email" { try await client.emailSignInCode(c) }
            }
            return nil
        } catch {
            return HubWords.problem(error, brand: brandName)
        }
    }

    /// The second step of a sign-in; nil when signed in.
    func answer(method: String, code: String) async -> String? {
        guard !signingOut else { return "Sign-out is finishing. Start signing in again in a moment." }
        guard let client, let auth, let c = challenge else { return "Sign in again." }
        let expectedSession = reviewSessionId
        do {
            let tokens = try await client.answer(c, method: method, code: code)
            challenge = nil
            try await accept(tokens, auth: auth, client: client, expectedSession: expectedSession)
            return nil
        } catch {
            return HubWords.problem(error, brand: brandName)
        }
    }

    func emailSignInCode() async -> String? {
        guard let client, let c = challenge else { return "Sign in again." }
        do { try await client.emailSignInCode(c); return nil } catch { return HubWords.problem(error, brand: brandName) }
    }

    func cancelChallenge() {
        challenge = nil
        reviewSessionId = UUID().uuidString
    }

    func forgot(email: String) async -> String? {
        guard let client else { return "Set the server address first." }
        do { try await client.forgot(tenant: brand.hubTenant, email: email); return nil } catch { return HubWords.problem(error, brand: brandName) }
    }

    func reset(email: String, code: String, password: String) async -> String? {
        guard let client else { return "Set the server address first." }
        do { try await client.reset(tenant: brand.hubTenant, email: email, code: code, password: password); return nil } catch { return HubWords.problem(error, brand: brandName) }
    }

    func register(name: String, email: String, password: String) async -> String? {
        guard !signingOut else { return "Sign-out is finishing. Try again in a moment." }
        guard let client, let auth else { return "Set the server address first." }
        let expectedSession = reviewSessionId
        do {
            let tokens = try await client.register(tenant: brand.hubTenant, email: email, password: password, name: name, device: deviceLabel)
            try await accept(tokens, auth: auth, client: client, expectedSession: expectedSession)
            return nil
        } catch {
            return HubWords.problem(error, brand: brandName)
        }
    }

    private var deviceLabel: String { Device.signInLabel(brand.name) }

    private func accept(_ tokens: HubTokens, auth: HubAuth, client: HubClient, expectedSession: String) async throws {
        guard !signingOut, reviewSessionId == expectedSession, self.client === client else { throw HubError(status: 409, message: "The sign-in changed. Start again.") }
        reviewSessionId = UUID().uuidString
        let installing = reviewSessionId
        // Another person's resume point is not this one's.
        if defaults.object(forKey: "hubLastUser") as? NSNumber != NSNumber(value: tokens.user.id) {
            defaults.removeObject(forKey: lastIdKey)
            resume = HubResumePoint()
            feed = HubSignalFeed()
        }
        defaults.set(NSNumber(value: tokens.user.id), forKey: "hubLastUser")
        await auth.accept(tokens)
        guard !signingOut, reviewSessionId == installing, self.client === client else {
            await auth.discard(refreshToken: tokens.refreshToken)
            throw HubError(status: 409, message: "The sign-in changed. Start again.")
        }
        signedIn = true
        email = tokens.user.email
        lastError = nil
        await refreshAccount()
        NotificationCenter.default.post(name: Notification.Name("DeskHubSessionChanged"), object: self)
        await catchUp()
        startStream()
        await offerPush()
    }

    /// End the session on the hub and forget it here.
    func signOut() async {
        guard !signingOut else { return }
        signingOut = true
        defer { signingOut = false }
        reviewSessionId = UUID().uuidString
        signedIn = false
        stopStream()
        let endingAuth = auth
        let endingClient = client
        let endingSession = reviewSessionId
        if let session = await endingAuth?.session { try? await endingClient?.logout(session.refreshToken) }
        await endingAuth?.signOut()
        if client === endingClient, reviewSessionId == endingSession { signedOutHere(reason: nil) }
    }

    private func signedOutHere(reason: String?) {
        NotificationCenter.default.post(name: Notification.Name("DeskSharingChanged"), object: self)
        stopStream()
        signedIn = false
        historyAccess = nil
        accounts = []
        switches = BrandSwitches()
        permissions = HubPermissions([])
        roleName = ""
        streamLine = "Not connected"
        lastError = reason
    }

    /// After a refusal: when the session has gone, show sign-in with the reason.
    private func settle(_ error: Error) async {
        if let auth, !(await auth.hasSession) {
            signedOutHere(reason: await auth.endedReason ?? "Sign in again.")
        } else {
            lastError = HubWords.problem(error, brand: brandName)
        }
    }

    // MARK: - account

    func refreshAccount() async {
        guard let client, signedIn else { return }
        do {
            let caps = try await client.capabilities()
            permissions = HubPermissions(caps.capabilities)
            roleName = caps.roleName
            accounts = try await client.accounts()
            switches = try await client.switches()
        } catch {
            await settle(error)
        }
    }

    func searchMt5Servers(_ query: String) async throws -> HubMt5Search {
        guard let client else { throw ConnectionProblem("Set the server address first.") }
        return try await client.searchMt5Servers(query)
    }

    /// The brand's record of an MT5 account, made when there is none. The
    /// broker's server list needs it; the password is never part of it.
    func account(login: Int64, server: String, broker: String) async throws -> HubAccount {
        guard let client else { throw ConnectionProblem("Set the server address first.") }
        let id = SavedMt5.id(login, server)
        if let known = accounts.first(where: { SavedMt5.id($0.login, $0.server) == id }) { return known }
        accounts = try await client.accounts()
        if let known = accounts.first(where: { SavedMt5.id($0.login, $0.server) == id }) { return known }
        let made = try await client.addAccount(NewHubAccount(login: login, server: server, broker: broker,
                                                             mode: SavedMt5.looksReal(server) ? "real" : "demo"))
        accounts = (try? await client.accounts()) ?? accounts + [made]
        return made
    }

    /// The native connection bundle the hub holds for one of your
    /// accounts, checked against that account. Never cached here.
    func nativeBundle(for account: HubAccount) async throws -> NativeBundle {
        guard let client else { throw ConnectionProblem("Set the server address first.") }
        let bundle = try NativeBundle.parse(try await client.nativeProfile(account.id))
        guard bundle.login == account.login, bundle.server.caseInsensitiveCompare(account.server) == .orderedSame else {
            throw ConnectionProblem("The profile \(brandName) sent is for another account")
        }
        return bundle
    }

    func removeAccount(_ account: HubAccount) async -> String? {
        guard let client else { return nil }
        do {
            try await client.deleteAccount(account.id)
            accounts = try await client.accounts()
            return nil
        } catch {
            return HubWords.problem(error, brand: brandName)
        }
    }

    // MARK: - signals

    /// Everything after the resume point: on launch, after a push, and before
    /// the stream opens.
    func catchUp() async {
        guard let client, signedIn else { return }
        do {
            let page = try await client.signals(since: resume.since ?? 0)
            for s in page.events { handle(s) }
            if page.events.isEmpty { resume.hello(latestId: page.latestId) }
            saveResume()
        } catch {
            await settle(error)
        }
    }

    private func handle(_ s: HubSignal) {
        guard resume.accept(s.id) else { return }
        feed.add(s)
        saveResume()
    }

    private func saveResume() {
        if let id = resume.since { defaults.set(NSNumber(value: id), forKey: lastIdKey) }
    }

    func becameActive() async {
        guard enabled else { return }
        if hubBrand == nil { await loadBrand() }
        guard signedIn else { return }
        await refreshAccount()
        await catchUp()
        startStream()
        await offerPush()
    }

    func enteredBackground() { stopStream() }

    private func startStream() {
        guard streamTask == nil, signedIn else { return }
        streamTask = Task { [weak self] in await self?.runStream() }
    }

    private func stopStream() {
        streamTask?.cancel()
        streamTask = nil
        streamLine = "Not connected"
    }

    private enum Ending { case dropped, reauth }

    /// `/v1/stream` while the app is in front: resume from the last id,
    /// refresh on `reauth` or a refused token, back off 1 s … 60 s otherwise.
    private func runStream() async {
        var attempt = 0
        while !Task.isCancelled {
            guard let client = self.client, let auth = self.auth else { return }
            guard await auth.hasSession else {
                signedOutHere(reason: await auth.endedReason)
                return
            }
            let token: String
            do {
                token = try await auth.accessToken()
            } catch {
                if !(await auth.hasSession) { signedOutHere(reason: await auth.endedReason); return }
                streamLine = "Cannot reach \(brandName); trying again"
                await pause(hubBackoff(attempt: attempt))
                attempt += 1
                continue
            }
            let socket = URLSession.shared.webSocketTask(with: client.streamRequest(since: resume.since, token: token))
            socket.resume()
            streamLine = "Connecting…"
            lastHeard = Date()
            // No frame for two heartbeats: the connection is dead even if
            // the socket has not noticed.
            let watchdog = Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                    guard let self else { return }
                    if Date().timeIntervalSince(self.lastHeard) > self.heartbeat * 2 + 15 {
                        socket.cancel(with: .goingAway, reason: nil)
                        return
                    }
                }
            }
            var ending = Ending.dropped
            do {
                receiving: while !Task.isCancelled {
                    let message = try await socket.receive()
                    lastHeard = Date()
                    guard case .string(let text) = message, let frame = HubFrame.parse(text) else { continue }
                    if let data = text.data(using: .utf8), let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                       let type = object["type"] as? String, ["hello", "chart", "markup", "markup_deleted", "chart_gone"].contains(type) {
                        NotificationCenter.default.post(name: Notification.Name("DeskSharingChanged"), object: self)
                    }
                    switch frame {
                    case let .hello(latestId, heartbeatSecs):
                        resume.hello(latestId: latestId)
                        saveResume()
                        heartbeat = TimeInterval(heartbeatSecs)
                        attempt = 0
                        streamLine = "Live"
                        // One may have been asked for while the line was down.
                        NotificationCenter.default.post(name: AppModel.leaseAsked, object: nil)
                    case .signal(let s):
                        handle(s)
                    case .ping(let id):
                        resume.ping(id)
                    case .reauth:
                        ending = .reauth
                        break receiving
                    case .other(let kind):
                        if kind == "account_disarm" { NotificationCenter.default.post(name: AppModel.leaseAsked, object: nil) }
                    }
                }
            } catch {
                if (socket.response as? HTTPURLResponse)?.statusCode == 401 { ending = .reauth }
            }
            watchdog.cancel()
            socket.cancel(with: .normalClosure, reason: nil)
            if Task.isCancelled { return }
            switch ending {
            case .reauth:
                do {
                    _ = try await auth.forceRefresh(stale: token)
                } catch {
                    if !(await auth.hasSession) { signedOutHere(reason: await auth.endedReason); return }
                    await pause(hubBackoff(attempt: attempt))
                    attempt += 1
                }
            case .dropped:
                streamLine = "Reconnecting…"
                await pause(hubBackoff(attempt: attempt))
                attempt += 1
                // Anything sent while the socket was down.
                await catchUp()
            }
        }
    }

    private func pause(_ seconds: TimeInterval) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    // MARK: - push (APNs)

    /// Ask for notifications and an APNs token when the hub can push this
    /// brand's iOS app. Without the push entitlement (not signed yet) iOS
    /// refuses the token and nothing else changes.
    private func offerPush() async {
        #if os(iOS)
        guard let client, signedIn else { return }
        guard let config = try? await client.pushConfig(), config.apns else { return }
        apnsOffered = true
        let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        guard granted else { return }
        UIApplication.shared.registerForRemoteNotifications()
        #endif
    }

    /// The APNs token iOS handed the app.
    func registerDevice(_ token: Data) async {
        guard let client, signedIn, apnsOffered else { return }
        let hex = token.map { String(format: "%02x", $0) }.joined()
        do {
            try await client.registerAPNs(token: hex)
        } catch {
            log.notice("APNs device not registered with the hub: \(HubWords.problem(error, brand: self.brandName), privacy: .public)")
        }
    }

    func pushRegistrationFailed(_ error: Error) {
        // Expected until the app is signed with the push entitlement.
        log.info("APNs registration unavailable: \(error.localizedDescription, privacy: .public)")
    }
}
