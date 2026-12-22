import Foundation

// gd-hub's wire types, as crates/talyon-hub serves them (docs/HUB.md),
// with the same names the Android app's HubModels.kt uses. Every field
// defaults when it is missing, so a newer hub never breaks an older app, and
// unknown keys are ignored.

/// `GET /v1/tenants/{id}`: what the sign-in screen shows before anyone signs in.
public struct HubBrand: Decodable, Equatable {
    public var id: String
    public var name: String
    public var accent: String
    /// A path on the hub ("/v1/tenants/tmt/logo"), or nil when there is no logo.
    public var logoURL: String?
    /// "open": the app may offer sign-up. "closed": staff hand out logins.
    public var registration: String

    public var signUpOpen: Bool { registration == "open" }

    enum CodingKeys: String, CodingKey { case id, name, accent, logoURL = "logo_url", registration }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.value(.id, "")
        name = try c.value(.name, "")
        accent = try c.value(.accent, "")
        logoURL = try c.optional(.logoURL)
        registration = try c.value(.registration, "closed")
    }
}

public struct HubTenant: Decodable, Equatable {
    public var id: String
    public var name: String
    public var accent: String
    public var status: String
    public var registration: String
    public var platform: Bool
    public var hasLogo: Bool

    enum CodingKeys: String, CodingKey { case id, name, accent, status, registration, platform, hasLogo = "has_logo" }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.value(.id, "")
        name = try c.value(.name, "")
        accent = try c.value(.accent, "")
        status = try c.value(.status, "active")
        registration = try c.value(.registration, "closed")
        platform = try c.value(.platform, false)
        hasLogo = try c.value(.hasLogo, false)
    }
}

public struct HubUser: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var tenantId: String
    public var email: String
    public var name: String
    /// The role's key: owner, admin, staff, customer, or a custom one.
    public var role: String
    public var roleName: String
    public var status: String

    enum CodingKeys: String, CodingKey {
        case id, email, name, role, status
        case tenantId = "tenant_id", roleName = "role_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.value(.id, 0)
        tenantId = try c.value(.tenantId, "")
        email = try c.value(.email, "")
        name = try c.value(.name, "")
        role = try c.value(.role, "")
        roleName = try c.value(.roleName, "")
        status = try c.value(.status, "active")
    }
}

/// A password accepted and a second factor owed (docs/HUB.md, Two-step sign-in).
public struct HubChallenge: Decodable, Equatable {
    public var token: String
    /// "totp", "email", "recovery": what this account can answer with.
    public var methods: [String]

    enum CodingKeys: String, CodingKey {
        case token = "mfa_token", methods
    }
}

/// What a sign-in came to: signed in, or a code still needed.
public enum HubSignIn: Equatable {
    case done(HubTokens)
    case needsCode(HubChallenge)
}

/// What sign-in, sign-up and refresh return. Expiries are seconds from now.
public struct HubTokens: Decodable, Equatable {
    public var accessToken: String
    public var accessExpiresIn: Int64
    public var refreshToken: String
    public var refreshExpiresIn: Int64
    public var user: HubUser
    public var tenant: HubTenant?

    enum CodingKeys: String, CodingKey {
        case user, tenant
        case accessToken = "access_token", accessExpiresIn = "access_expires_in"
        case refreshToken = "refresh_token", refreshExpiresIn = "refresh_expires_in"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        accessToken = try c.decode(String.self, forKey: .accessToken)
        accessExpiresIn = try c.value(.accessExpiresIn, 900)
        refreshToken = try c.decode(String.self, forKey: .refreshToken)
        refreshExpiresIn = try c.value(.refreshExpiresIn, 0)
        user = try c.decode(HubUser.self, forKey: .user)
        tenant = try c.optional(.tenant)
    }

    public init(accessToken: String, accessExpiresIn: Int64, refreshToken: String, refreshExpiresIn: Int64, user: HubUser, tenant: HubTenant? = nil) {
        self.accessToken = accessToken
        self.accessExpiresIn = accessExpiresIn
        self.refreshToken = refreshToken
        self.refreshExpiresIn = refreshExpiresIn
        self.user = user
        self.tenant = tenant
    }
}

extension HubUser {
    public init(id: Int64, email: String = "", role: String = "customer") {
        self.id = id
        self.tenantId = ""
        self.email = email
        self.name = ""
        self.role = role
        self.roleName = ""
        self.status = "active"
    }
}

/// `GET /v1/me/capabilities`, read from the hub's database on each call.
public struct HubCapabilities: Decodable, Equatable {
    public var role: String
    public var roleName: String
    public var owner: Bool
    public var capabilities: [String]
    public var actsOnOtherBrands: Bool
    public var tenant: HubTenant?

    enum CodingKeys: String, CodingKey {
        case role, owner, capabilities, tenant
        case roleName = "role_name", actsOnOtherBrands = "acts_on_other_brands"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        role = try c.value(.role, "")
        roleName = try c.value(.roleName, "")
        owner = try c.value(.owner, false)
        capabilities = try c.value(.capabilities, [])
        actsOnOtherBrands = try c.value(.actsOnOtherBrands, false)
        tenant = try c.optional(.tenant)
    }
}

/// An MT5 account registered with the hub. There is no password here, ever.
public struct HubAccount: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var userId: Int64
    public var login: Int64
    public var server: String
    public var broker: String
    public var mode: String

    enum CodingKeys: String, CodingKey {
        case id, login, server, broker, mode
        case userId = "user_id"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.value(.id, 0)
        userId = try c.value(.userId, 0)
        login = try c.value(.login, 0)
        server = try c.value(.server, "")
        broker = try c.value(.broker, "")
        mode = try c.value(.mode, "real")
    }
}

/// One MT5 server in the hub's broker list (`GET /v1/mt5/servers`).
public struct HubMt5Server: Decodable, Equatable, Identifiable {
    /// Exactly as the broker spells it: the login compares it character for character.
    public var name: String
    public var company: String
    /// "demo" or "real", going by the server's name.
    public var mode: String
    /// Empty when the broker publishes no address this phone could reach.
    public var addresses: [String]

    public var id: String { name }
    public var reachable: Bool { !addresses.isEmpty }

    enum CodingKeys: String, CodingKey { case name, company, mode, addresses }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.value(.name, "")
        company = try c.value(.company, "")
        mode = try c.value(.mode, "real")
        addresses = try c.value(.addresses, [])
    }
}

public struct HubMt5Broker: Decodable, Equatable {
    public var company: String
    public var servers: [HubMt5Server]

    enum CodingKeys: String, CodingKey { case company, servers }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        company = try c.value(.company, "")
        servers = try c.value(.servers, [])
    }
}

/// A broker to offer before anything is typed, and what to search for to list its servers.
public struct HubSuggestedBroker: Decodable, Equatable {
    public var name: String
    public var query: String

    enum CodingKeys: String, CodingKey { case name, query }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.value(.name, "")
        query = try c.value(.query, "")
    }
}

public struct HubMt5Search: Decodable, Equatable {
    public var brokers: [HubMt5Broker]
    public var suggested: [HubSuggestedBroker]
    /// More matched than is listed.
    public var truncated: Bool

    enum CodingKeys: String, CodingKey { case brokers, suggested, truncated }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        brokers = try c.value(.brokers, [])
        suggested = try c.value(.suggested, [])
        truncated = try c.value(.truncated, false)
    }

    public func lists(_ server: String) -> Bool {
        let wanted = server.trimmingCharacters(in: .whitespaces)
        return brokers.contains { $0.servers.contains { $0.name.caseInsensitiveCompare(wanted) == .orderedSame } }
    }
}

/// `POST /v1/accounts`. Exactly these four fields: the hub refuses a body with
/// any key that looks like a password, and this type cannot carry one.
public struct NewHubAccount: Encodable, Equatable {
    public var login: Int64
    public var server: String
    public var broker: String
    /// "demo", "contest" or "real".
    public var mode: String

    public init(login: Int64, server: String, broker: String = "", mode: String = "real") {
        self.login = login
        self.server = server.trimmingCharacters(in: .whitespacesAndNewlines)
        self.broker = broker.trimmingCharacters(in: .whitespacesAndNewlines)
        self.mode = mode
    }
}

public struct HubCall: Decodable, Equatable {
    public var symbol: String
    /// "buy" | "sell"; nil when the message did not say.
    public var side: String?
    public var entries: [Double]
    public var entryIsRange: Bool
    public var market: Bool
    public var stop: Double?
    public var hardStop: Double?
    public var targets: [Double]

    enum CodingKeys: String, CodingKey {
        case symbol, side, entries, market, stop, targets
        case entryIsRange = "entry_is_range", hardStop = "hard_stop"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        symbol = try c.value(.symbol, "")
        side = try c.optional(.side)
        entries = try c.value(.entries, [])
        entryIsRange = try c.value(.entryIsRange, false)
        market = try c.value(.market, false)
        stop = try c.optional(.stop)
        hardStop = try c.optional(.hardStop)
        targets = try c.value(.targets, [])
    }
}

/// One signal event: a call, a management message or a cancel (docs/HUB.md).
public struct HubSignal: Decodable, Equatable, Identifiable {
    public var id: Int64
    /// call | management | cancel
    public var kind: String
    public var channelId: Int64
    public var channel: String
    public var messageId: Int64
    public var replyTo: Int64?
    public var edited: Bool
    public var voice: Bool
    public var atMs: Int64
    public var receivedMs: Int64
    public var text: String
    public var call: HubCall?
    /// Tagged objects: {"type":"set_stop","price":4385}, {"type":"breakeven"}, …
    public var actions: [JSONValue]

    /// The same channel message: an edit replaces what was shown for it.
    public var messageKey: String { "\(channelId):\(messageId)" }

    enum CodingKeys: String, CodingKey {
        case id, kind, channel, edited, voice, text, call, actions
        case channelId = "channel_id", messageId = "message_id", replyTo = "reply_to"
        case atMs = "at_ms", receivedMs = "received_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int64.self, forKey: .id)
        kind = try c.value(.kind, "call")
        channelId = try c.value(.channelId, 0)
        channel = try c.value(.channel, "")
        messageId = try c.value(.messageId, 0)
        replyTo = try c.optional(.replyTo)
        edited = try c.value(.edited, false)
        voice = try c.value(.voice, false)
        atMs = try c.value(.atMs, 0)
        receivedMs = try c.value(.receivedMs, 0)
        text = try c.value(.text, "")
        call = try c.optional(.call)
        actions = try c.value(.actions, [])
    }
}

public struct HubSignalPage: Decodable, Equatable {
    public var events: [HubSignal]
    public var latestId: Int64

    enum CodingKeys: String, CodingKey { case events, latestId = "latest_id" }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        events = try c.value(.events, [])
        latestId = try c.value(.latestId, 0)
    }
}

/// `GET /v1/push/config`. `webpush` is nil when the hub has no Web Push set up;
/// `apns` says whether this brand's iOS app can be pushed.
public struct HubPushConfig: Decodable, Equatable {
    public var vapidPublicKey: String?
    public var apns: Bool

    enum CodingKeys: String, CodingKey { case webpush, apns }
    enum WebPushKeys: String, CodingKey { case vapidPublicKey = "vapid_public_key" }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        apns = try c.value(.apns, false)
        if c.contains(.webpush), try !c.decodeNil(forKey: .webpush) {
            let w = try c.nestedContainer(keyedBy: WebPushKeys.self, forKey: .webpush)
            vapidPublicKey = try w.optional(.vapidPublicKey)
        } else {
            vapidPublicKey = nil
        }
    }
}

// MARK: - admin

public struct HubRole: Decodable, Equatable, Identifiable {
    public var key: String
    public var name: String
    public var builtin: Bool
    public var capabilities: [String]
    public var users: Int64
    public var editableByYou: Bool
    public var id: String { key }

    enum CodingKeys: String, CodingKey { case key, name, builtin, capabilities, users, editableByYou = "editable_by_you" }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.value(.key, "")
        name = try c.value(.name, "")
        builtin = try c.value(.builtin, false)
        capabilities = try c.value(.capabilities, [])
        users = try c.value(.users, 0)
        editableByYou = try c.value(.editableByYou, false)
    }
}

public struct HubGrant: Decodable, Equatable {
    public var channelId: Int64
    public var allow: Bool

    enum CodingKeys: String, CodingKey { case channelId = "channel_id", allow }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        channelId = try c.value(.channelId, 0)
        allow = try c.value(.allow, false)
    }
}

/// A channel the platform offers this brand, and how the brand hands it out.
public struct HubOffer: Decodable, Equatable, Identifiable {
    public var channelId: Int64
    public var name: String
    public var label: String
    /// Always "grant": only customers granted it receive it. An older hub's
    /// "ib" reads as "grant".
    public var access: String
    public var live: Bool
    public var id: Int64 { channelId }

    enum CodingKeys: String, CodingKey { case channelId = "channel_id", name, label, access, live }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        channelId = try c.value(.channelId, 0)
        name = try c.value(.name, "")
        label = try c.value(.label, "")
        _ = try c.value(.access, "grant")
        access = "grant"
        live = try c.value(.live, false)
    }
}

public struct HubAuditRow: Decodable, Equatable, Identifiable {
    public var id: Int64
    public var atMs: Int64
    public var actor: Int64?
    public var action: String
    public var target: String

    enum CodingKeys: String, CodingKey { case id, atMs = "at_ms", actor, action, target }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.value(.id, 0)
        atMs = try c.value(.atMs, 0)
        actor = try c.optional(.actor)
        action = try c.value(.action, "")
        target = try c.value(.target, "")
    }
}

// Response envelopes: the hub wraps each list in a named key.
struct HubAccountsEnvelope: Decodable { var accounts: [HubAccount] }
struct HubAccountEnvelope: Decodable { var account: HubAccount }
struct HubUsersEnvelope: Decodable { var users: [HubUser] }
struct HubRolesEnvelope: Decodable { var roles: [HubRole] }
struct HubGrantsEnvelope: Decodable {
    var grants: [HubGrant]
    enum CodingKeys: String, CodingKey { case grants }
    init(from decoder: Decoder) throws {
        grants = try decoder.container(keyedBy: CodingKeys.self).value(.grants, [])
    }
}
struct HubOffersEnvelope: Decodable { var channels: [HubOffer] }
struct HubAuditEnvelope: Decodable { var audit: [HubAuditRow] }

/// The caller identity and current channel grants from the authenticated `/v1/me`.
public struct HubHistoryAccess: Decodable {
    public struct User: Decodable {
        public let id: Int64
        public let tenantId: String
        enum CodingKeys: String, CodingKey { case id, tenantId = "tenant_id" }
    }
    public let user: User
    public let entitledChannels: [Int64]
    enum CodingKeys: String, CodingKey { case user, entitledChannels = "entitled_channels" }
}
