import Foundation

/// A failed hub call: the HTTP status and the hub's `error` text. Status 0 is
/// a hub that could not be reached at all.
public struct HubError: Error, Equatable, LocalizedError {
    public var status: Int
    public var message: String

    public init(status: Int, message: String) {
        self.status = status
        self.message = message
    }

    public var isUnauthorized: Bool { status == 401 }
    public var isForbidden: Bool { status == 403 }

    /// Not signed in, or the session has ended.
    public static let signedOut = HubError(status: 401, message: "sign in again")

    public var errorDescription: String? { HubWords.problem(self, brand: "the server") }

    /// Reads `{"error": "..."}`; anything else keeps the start of the body.
    public static func parse(status: Int, body: Data) -> HubError {
        let obj = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any]
        if let text = obj?["error"] as? String { return HubError(status: status, message: text) }
        let raw = String(decoding: body.prefix(200), as: UTF8.self)
        return HubError(status: status, message: raw.isEmpty ? "http \(status)" : raw)
    }
}

/// What stays on the phone between launches: the refresh token and who it
/// belongs to. The access token is never stored.
public struct HubStoredSession: Codable, Equatable {
    public var refreshToken: String
    public var userId: Int64
    public var email: String
    public var tenantId: String?

    public init(refreshToken: String, userId: Int64, email: String, tenantId: String? = nil) {
        self.refreshToken = refreshToken
        self.userId = userId
        self.email = email
        self.tenantId = tenantId
    }
}

/// Where the refresh token lives: the Keychain in the app, memory in tests.
public protocol HubTokenStore: AnyObject {
    func read() -> HubStoredSession?
    func write(_ session: HubStoredSession?)
}

/// The hub session. One per app, shared by every screen and the stream.
///
/// Refresh tokens work once, and presenting a spent one revokes the whole
/// session on the hub, so two refreshes must never race: every caller waits
/// on the one refresh in flight. The new refresh token is saved before the
/// new access token is handed out, so a crash in between cannot leave the
/// phone holding only a spent one.
public actor HubAuth {
    public typealias Refresher = (String) async throws -> HubTokens

    /// Refresh this long before the access token expires.
    public static let margin: TimeInterval = 60

    private let store: HubTokenStore
    private let refresher: Refresher
    private let now: () -> Date
    private var access: String?
    private var accessExpiry = Date.distantPast
    private var refreshing: Task<String, Error>?
    private var generation = UUID()
    /// Why the last session ended, for the sign-in screen; nil after a sign-in.
    public private(set) var endedReason: String?

    public init(store: HubTokenStore, now: @escaping () -> Date = Date.init, refresher: @escaping Refresher) {
        self.store = store
        self.now = now
        self.refresher = refresher
    }

    /// A refresh token is on the phone.
    public var hasSession: Bool { store.read() != nil }

    public var session: HubStoredSession? { store.read() }

    /// Stable across refresh, replaced by a new sign-in or sign-out.
    public var sessionAuthority: UUID? { store.read() == nil ? nil : generation }

    public func requireAuthority(_ expected: UUID) throws {
        guard sessionAuthority == expected else { throw HubError(status: 409, message: "The signed-in session changed. Refresh before reviewing again.") }
    }

    public func endSession(authority: UUID, reason: String) {
        if sessionAuthority == authority { signOut(reason: reason) }
    }

    /// Take a new token pair from sign-in, sign-up or refresh.
    public func accept(_ tokens: HubTokens) {
        refreshing?.cancel()
        refreshing = nil
        generation = UUID()
        install(tokens)
    }

    private func install(_ tokens: HubTokens) {
        store.write(HubStoredSession(refreshToken: tokens.refreshToken, userId: tokens.user.id, email: tokens.user.email,
                                     tenantId: tokens.user.tenantId.isEmpty ? nil : tokens.user.tenantId))
        access = tokens.accessToken
        accessExpiry = now().addingTimeInterval(TimeInterval(tokens.accessExpiresIn))
        endedReason = nil
    }

    /// A usable access token, refreshing first when it is within `margin` of expiry.
    public func accessToken() async throws -> String {
        if let a = access, now() < accessExpiry.addingTimeInterval(-HubAuth.margin) { return a }
        return try await refresh()
    }

    /// The hub refused `stale` (a 401, or `reauth` on the stream). Refresh,
    /// unless another caller already has: then its token is the answer.
    public func forceRefresh(stale: String) async throws -> String {
        if let a = access, a != stale, now() < accessExpiry.addingTimeInterval(-HubAuth.margin) { return a }
        if access == stale { access = nil }
        return try await refresh()
    }

    /// Forget the session on this phone. The caller tells the hub (logout).
    public func signOut(reason: String? = nil) {
        generation = UUID()
        refreshing?.cancel()
        refreshing = nil
        access = nil
        accessExpiry = .distantPast
        store.write(nil)
        endedReason = reason
    }

    public func discard(refreshToken: String) {
        if store.read()?.refreshToken == refreshToken { signOut() }
    }

    private func refresh() async throws -> String {
        if let inFlight = refreshing { return try await inFlight.value }
        guard let saved = store.read() else { throw HubError.signedOut }
        let expected = generation
        let task = Task { try await self.performRefresh(saved.refreshToken, generation: expected) }
        refreshing = task
        return try await task.value
    }

    private func performRefresh(_ token: String, generation expected: UUID) async throws -> String {
        defer { if generation == expected { refreshing = nil } }
        do {
            let tokens = try await refresher(token)
            // Signed out while the refresh was in flight: do not bring the session back.
            try Task.checkCancellation()
            guard generation == expected, let stored = store.read(), stored.refreshToken == token,
                  stored.userId == tokens.user.id,
                  stored.tenantId == (tokens.user.tenantId.isEmpty ? nil : tokens.user.tenantId) else { throw HubError.signedOut }
            install(tokens)
            return tokens.accessToken
        } catch let e as HubError where e.isUnauthorized {
            // Spent, expired or revoked: this session is over on every phone.
            if generation == expected { signOut(reason: "Your session ended. Sign in again.") }
            throw e
        }
    }
}
