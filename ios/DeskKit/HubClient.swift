import Foundation
import CoreFoundation

/// Sends one request and answers the body and the HTTP status. The app uses
/// URLSession; tests use a fake.
public protocol HubTransport {
    func send(_ request: URLRequest) async throws -> (Data, Int)
}

final class HubRedirectPolicy: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

public struct URLSessionHubTransport: HubTransport {
    private let session: URLSession

    public init(session: URLSession? = nil) {
        if let session {
            self.session = session
        } else {
            let config = URLSessionConfiguration.ephemeral
            config.timeoutIntervalForRequest = 15
            config.waitsForConnectivity = false
            self.session = URLSession(configuration: config, delegate: HubRedirectPolicy(), delegateQueue: nil)
        }
    }

    public func send(_ request: URLRequest) async throws -> (Data, Int) {
        do {
            let (data, response) = try await session.data(for: request)
            return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
        } catch let e as URLError {
            // Unreachable: status 0, so the words say "cannot reach", not a code.
            throw HubError(status: 0, message: e.localizedDescription)
        }
    }
}

/// The client for gd-hub (docs/HUB.md): sign-in, the caller's own accounts
/// and signals, push devices, and a brand's administration. A client made
/// without `auth` can only make the public calls.
public final class HubClient {
    public let baseURL: URL
    private let transport: HubTransport
    public let auth: HubAuth?

    public init(baseURL: URL, transport: HubTransport = URLSessionHubTransport(), auth: HubAuth? = nil) {
        self.baseURL = baseURL
        self.transport = transport
        self.auth = auth
    }

    /// "hub.example.com" or "https://hub.example.com/" → a URL. https:// is
    /// assumed when no scheme was typed. Nil for anything unusable, and for
    /// empty text, which means the hub is not used at all.
    public static func hubURL(_ text: String) -> URL? {
        var t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while t.hasSuffix("/") { t.removeLast() }
        guard !t.isEmpty else { return nil }
        if !t.contains("://") { t = "https://" + t }
        guard let url = URL(string: t), let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
              let host = url.host, !host.isEmpty, url.query == nil, url.fragment == nil else { return nil }
        return url
    }

    /// `/v1/stream` as a WebSocket URL, resuming after `since` when there is one.
    public static func streamURL(base: URL, since: Int64?) -> URL {
        var text = base.absoluteString
        while text.hasSuffix("/") { text.removeLast() }
        if text.lowercased().hasPrefix("https://") { text = "wss://" + text.dropFirst("https://".count) }
        else if text.lowercased().hasPrefix("http://") { text = "ws://" + text.dropFirst("http://".count) }
        text += "/v1/stream"
        if let since { text += "?since=\(since)" }
        return URL(string: text)!
    }

    /// The stream's opening request, with the bearer token.
    public func streamRequest(since: Int64?, token: String) -> URLRequest {
        var r = URLRequest(url: HubClient.streamURL(base: baseURL, since: since))
        r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        return r
    }

    // MARK: - public

    public func brand(_ tenant: String) async throws -> HubBrand {
        try decode(try await send("GET", "/v1/tenants/\(Self.component(tenant))"))
    }

    /// The logo at `path` (from `HubBrand.logoURL`).
    public func logo(path: String) async throws -> Data {
        guard path.hasPrefix("/v1/tenants/") else { throw HubError(status: 400, message: "not a logo path") }
        return try await send("GET", path)
    }

    public func login(tenant: String, email: String, password: String, device: String) async throws -> HubSignIn {
        let body = ["tenant": tenant, "email": email.trimmingCharacters(in: .whitespaces), "password": password, "device": device]
        let data = try await send("POST", "/v1/auth/login", json: body)
        if let flag = try? JSONSerialization.jsonObject(with: data) as? [String: Any], flag["mfa_required"] as? Bool == true {
            return .needsCode(try decode(data))
        }
        return .done(try decode(data))
    }

    /// Answers a sign-in's second step: `method` is "totp", "email" or "recovery".
    public func answer(_ challenge: HubChallenge, method: String, code: String) async throws -> HubTokens {
        let body = ["mfa_token": challenge.token, "method": method, "code": code.trimmingCharacters(in: .whitespaces)]
        return try decode(try await send("POST", "/v1/auth/mfa", json: body))
    }

    public func emailSignInCode(_ challenge: HubChallenge) async throws {
        _ = try await send("POST", "/v1/auth/mfa/email", json: ["mfa_token": challenge.token])
    }

    /// Mails a reset code when the email has a login; answers the same either way.
    public func forgot(tenant: String, email: String) async throws {
        _ = try await send("POST", "/v1/auth/forgot", json: ["tenant": tenant, "email": email.trimmingCharacters(in: .whitespaces)])
    }

    public func reset(tenant: String, email: String, code: String, password: String) async throws {
        let body = ["tenant": tenant, "email": email.trimmingCharacters(in: .whitespaces), "code": code.trimmingCharacters(in: .whitespaces), "password": password]
        _ = try await send("POST", "/v1/auth/reset", json: body)
    }

    public func register(tenant: String, email: String, password: String, name: String, device: String) async throws -> HubTokens {
        let body = ["tenant": tenant, "email": email.trimmingCharacters(in: .whitespaces), "password": password,
                    "name": name.trimmingCharacters(in: .whitespaces), "device": device]
        return try decode(try await send("POST", "/v1/auth/register", json: body))
    }

    public func refresh(_ refreshToken: String) async throws -> HubTokens {
        try decode(try await send("POST", "/v1/auth/refresh", json: ["refresh_token": refreshToken]))
    }

    public func logout(_ refreshToken: String) async throws {
        _ = try await send("POST", "/v1/auth/logout", json: ["refresh_token": refreshToken])
    }

    // MARK: - signed in

    public func capabilities() async throws -> HubCapabilities { try decode(try await authed("GET", "/v1/me/capabilities")) }

    public func capabilitiesJSON() async throws -> Data { try await authed("GET", "/v1/me/capabilities") }

    public func sharedMarkup(chartId: Int64) async throws -> Data {
        guard chartId > 0 else { throw HubError(status: 400, message: "Invalid shared chart identifier") }
        return try await authed("GET", "/v1/charts/\(chartId)")
    }

    public func sharedCharts() async throws -> Data {
        try await authed("GET", "/v1/charts")
    }

    public func createPrivateChart(symbol: String, timeframe: String) async throws {
        _ = try await authed("POST", "/v1/charts", body: try Self.json(["symbol": symbol, "timeframe": timeframe, "visibility": "private", "live": false]))
    }

    public func putSharedDrawing(chartId: Int64, drawingId: String, payload: Data, expectedVersion: Int64) async throws {
        guard expectedVersion > 0, chartId > 0, drawingId.range(of: "^[A-Za-z0-9_-]{1,64}$", options: .regularExpression) != nil,
              payload.count <= 8192 else { throw HubError(status: 400, message: "Invalid chart drawing request") }
        guard var object = try JSONSerialization.jsonObject(with: payload) as? [String: Any], object["id"] as? String == drawingId else {
            throw HubError(status: 400, message: "Invalid drawing identifier")
        }
        object = object.filter { ["shape", "points", "text", "colour", "width", "alert", "timeframe"].contains($0.key) }
        _ = try await authed("PUT", "/v1/charts/\(chartId)/drawings/\(drawingId)?expected_version=\(expectedVersion)", body: try Self.json(object))
    }

    public func deleteSharedDrawing(chartId: Int64, drawingId: String, expectedVersion: Int64) async throws {
        guard expectedVersion > 0, chartId > 0, drawingId.range(of: "^[A-Za-z0-9_-]{1,64}$", options: .regularExpression) != nil else { throw HubError(status: 400, message: "Invalid chart or drawing identifier") }
        _ = try await authed("DELETE", "/v1/charts/\(chartId)/drawings/\(drawingId)?expected_version=\(expectedVersion)")
    }

    public func updateChartSharing(chartId: Int64, visibility: String, live: Bool, expectedVersion: Int64) async throws {
        guard expectedVersion > 0, chartId > 0, ["private", "followers", "brand"].contains(visibility) else { throw HubError(status: 400, message: "Invalid chart or audience") }
        _ = try await authed("PATCH", "/v1/charts/\(chartId)?expected_version=\(expectedVersion)", body: try Self.json(["visibility": visibility, "live": live]))
    }

    public func setChartCopy(chartId: Int64, copying: Bool, expectedVersion: Int64) async throws {
        guard chartId > 0, !copying || expectedVersion > 0 else { throw HubError(status: 400, message: "Review the current chart detail before copying") }
        let path = "/v1/charts/\(chartId)/copy" + (copying ? "?expected_version=\(expectedVersion)" : "")
        _ = try await authed(copying ? "PUT" : "DELETE", path, body: copying ? Data("{}".utf8) : nil, refreshOn401: false)
    }

    public func historyAccess() async throws -> HubHistoryAccess {
        try decode(try await authed("GET", "/v1/me"))
    }

    public func accounts() async throws -> [HubAccount] {
        try (decode(try await authed("GET", "/v1/accounts")) as HubAccountsEnvelope).accounts
    }

    /// Register an MT5 account: login, server, broker and mode. The password
    /// stays on the phone.
    public func addAccount(_ account: NewHubAccount) async throws -> HubAccount {
        let body = try JSONEncoder().encode(account)
        return try (decode(try await authed("POST", "/v1/accounts", body: body)) as HubAccountEnvelope).account
    }

    public func deleteAccount(_ id: Int64) async throws { _ = try await authed("DELETE", "/v1/accounts/\(id)") }

    /// MT5 brokers and their servers by broker or server name. An empty
    /// `query` returns only brokers to suggest.
    public func searchMt5Servers(_ query: String) async throws -> HubMt5Search {
        // Alphanumerics only: `&`, `+` and `#` are legal in a URL but would change the query.
        let q = query.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
        return try decode(try await authed("GET", "/v1/mt5/servers?q=\(q)"))
    }

    /// The native connection bundle for one of the caller's accounts,
    /// as the Android app imports it. Never cached.
    public func nativeProfile(_ id: Int64) async throws -> Data { try await authed("GET", "/v1/accounts/\(id)/native-profile") }

    public func signals(since: Int64, limit: Int = 100) async throws -> HubSignalPage {
        try decode(try await authed("GET", "/v1/signals?since=\(max(0, since))&limit=\(limit)"))
    }

    public func pushConfig() async throws -> HubPushConfig { try decode(try await authed("GET", "/v1/push/config")) }

    /// This phone's APNs device token, as hex.
    public func registerAPNs(token: String) async throws {
        _ = try await authed("POST", "/v1/devices", body: try Self.json(["kind": "apns", "token": token]))
    }

    // MARK: - paper accounts

    public func paperAccounts() async throws -> PaperList { try decode(try await authed("GET", "/v1/paper/accounts")) }
    public func addPaperAccount(_ form: PaperForm) async throws { _ = try await authed("POST", "/v1/paper/accounts", body: try form.json()) }
    public func renamePaperAccount(_ id: String, name: String) async throws {
        _ = try await authed("PATCH", "/v1/paper/accounts/\(Self.component(id))", body: try Self.json(["name": name]))
    }
    public func resetPaperAccount(_ id: String) async throws {
        _ = try await authed("POST", "/v1/paper/accounts/\(Self.component(id))/reset", body: Data("{}".utf8), refreshOn401: false)
    }
    public func deletePaperAccount(_ id: String) async throws { _ = try await authed("DELETE", "/v1/paper/accounts/\(Self.component(id))") }
    /// The body carries its own `client_mutation_id`, so sending it again never places a second order.
    public func placePaperOrder(_ id: String, body: Data) async throws {
        _ = try await authed("POST", "/v1/paper/accounts/\(Self.component(id))/orders", body: body)
    }
    public func changePaperOrder(_ account: String, order: Int64, price: Double, sl: Double, tp: Double) async throws {
        _ = try await authed("PATCH", "/v1/paper/accounts/\(Self.component(account))/orders/\(order)", body: try Self.json(["price": price, "sl": sl, "tp": tp]))
    }
    public func cancelPaperOrder(_ account: String, order: Int64) async throws {
        _ = try await authed("DELETE", "/v1/paper/accounts/\(Self.component(account))/orders/\(order)")
    }
    public func changePaperPosition(_ account: String, position: Int64, sl: Double, tp: Double) async throws {
        _ = try await authed("PATCH", "/v1/paper/accounts/\(Self.component(account))/positions/\(position)", body: try Self.json(["sl": sl, "tp": tp]))
    }
    /// Sent once: an answer that is lost is never followed by a second close.
    public func closePaperPosition(_ account: String, position: Int64, percent: Double, reason: String = "Closed by you") async throws {
        _ = try await authed("POST", "/v1/paper/accounts/\(Self.component(account))/positions/\(position)/close",
                             body: try Self.json(["close_pct": percent, "reason": reason]), refreshOn401: false)
    }
    public func paperConfig(_ id: String) async throws -> Data { try await authed("GET", "/v1/paper/accounts/\(Self.component(id))/config") }
    public func savePaperConfig(_ id: String, _ body: Data) async throws {
        _ = try await authed("PUT", "/v1/paper/accounts/\(Self.component(id))/config", body: body)
    }

    // MARK: - the chart

    public func marketBars(symbol: String, timeframe: String, count: Int = 500, before: Int64? = nil) async throws -> [CoreBar] {
        let query = "?symbol=\(Self.component(symbol))&tf=\(Self.component(timeframe))&count=\(count)" + (before.map { "&before=\($0)" } ?? "")
        let data = auth == nil ? try await send("GET", "/v1/public/market/bars" + query) : try await authed("GET", "/v1/market/bars" + query)
        // A plain list, or one inside {"bars": [...]}.
        if let bars = try? JSONDecoder().decode([CoreBar].self, from: data) { return bars }
        return try (decode(data) as HubBarsEnvelope).bars
    }
    private struct HubBarsEnvelope: Decodable { let bars: [CoreBar] }

    /// The releases the brand keeps, for when no MT5 account is connected.
    public func calendar() async throws -> NewsCalendar { try NewsCalendar.parse(try await authed("GET", "/v1/market/calendar?symbol=")) }

    public func chartWorkspace() async throws -> Data { try await authed("GET", "/v1/me/chart-workspace") }
    /// Puts a view where others in the brand can look at it. Answers with its link.
    public func shareChartView(_ view: ChartView) async throws -> URL {
        let answer = try RawJSON.object(try await authed("POST", "/v1/charts/share-view", body: try RawJSON.data(["title": view.name, "view": view.json] as [String: Any]), refreshOn401: false))
        guard let path = RawJSON.text(answer["url_path"]), let url = URL(string: path, relativeTo: baseURL)?.absoluteURL else { throw ConnectionProblem("The brand did not send the link.") }
        return url
    }
    public func sharedChartView(_ slug: String) async throws -> (view: ChartView, owner: String) {
        try ChartView.shared(try await authed("GET", "/v1/charts/shared/\(Self.component(slug))"), nowMs: Int64(Date().timeIntervalSince1970 * 1000))
    }
    public func saveChartWorkspace(_ body: Data) async throws -> Data { try await authed("PUT", "/v1/me/chart-workspace", body: body) }

    // MARK: - the script marketplace

    public func scriptMarketplaceJSON(query: String, sort: String, verifiedOnly: Bool) async throws -> Data {
        guard ["trending", "top_rated", "verified", "most_installed"].contains(sort) else { throw HubError(status: 400, message: "Choose a sort order.") }
        let q = query.trimmingCharacters(in: .whitespaces)
        return try await authed("GET", "/v1/scripts/marketplace?sort=\(sort)" + (q.isEmpty ? "" : "&q=\(Self.component(q))") + (verifiedOnly ? "&verified_only=true" : ""))
    }
    public func rateScript(_ id: Int64, stars: Int?) async throws {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid script.") }
        if let stars { _ = try await authed("POST", "/v1/scripts/\(id)/boost", body: try Self.json(["rating": stars, "review": ""])) }
        else { _ = try await authed("DELETE", "/v1/scripts/\(id)/boost") }
    }

    /// Starts the free days of a script that is paid for.
    public func startScriptTrial(_ id: Int64) async throws {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid script.") }
        _ = try await authed("POST", "/v1/scripts/\(id)/trial", body: try Self.json([:]))
    }
    /// Runs an installed script on the brand's server, so its code is never sent here. Answers with what it drew.
    public func runInstalledScript(_ id: Int64, symbol: String, timeframe: String, bars: [CoreBar], inputs: [String: Any]) async throws -> [String: Any] {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid script.") }
        let body: [String: Any] = ["symbol": symbol, "tf": timeframe, "inputs": inputs, "bars": bars.map(\.json)]
        return RawJSON.dict(try RawJSON.object(try await authed("POST", "/v1/scripts/\(id)/run", body: try RawJSON.data(body)))["result"])
    }

    // MARK: - brand administration (/v1/admin)

    public func users(query: String = "") async throws -> [HubUser] {
        let q = query.isEmpty ? "" : "?q=\(Self.component(query))"
        return try (decode(try await authed("GET", "/v1/admin/users\(q)")) as HubUsersEnvelope).users
    }

    public func usersJSON(query: String) async throws -> Data {
        guard query.count <= 200 else { throw HubError(status: 400, message: "Search is limited to 200 characters") }
        return try await authed("GET", "/v1/admin/users" + (query.isEmpty ? "" : "?q=\(Self.component(query))"))
    }

    public func telegramJSON() async throws -> Data {
        let data = try await authed("GET", "/v1/admin/telegram")
        return try HubTelegramConfiguration.response(data)
    }

    public func setTelegramJSON(tokenAction: String, token: String, groups: String, expectedVersion: String) async throws -> Data {
        guard let version = Int64(expectedVersion), version >= 0, String(version) == expectedVersion else {
            throw HubError(status: 400, message: "Refresh and review the Telegram configuration again.")
        }
        let body = try HubTelegramConfiguration.request(tokenAction: tokenAction, token: token, groups: groups)
        let data = try await authed("PUT", "/v1/admin/telegram?expected_version=\(version)", body: body)
        return try HubTelegramConfiguration.response(data, after: expectedVersion)
    }

    public func brokerProfilesJSON() async throws -> Data {
        return try await authed("GET", "/v1/admin/native-profiles")
    }

    public func importBrokerProfile(_ profile: NativeProfileImport, updatedMs: String) async throws -> Data {
        let query: String
        if updatedMs == "absent" { query = "expect_absent=true" }
        else {
            guard let reviewed = Int64(updatedMs), reviewed >= 0, String(reviewed) == updatedMs else {
                throw HubError(status: 400, message: "Invalid import replacement review")
            }
            query = "expected_updated_ms=\(updatedMs)"
        }
        return try await authed("POST", "/v1/admin/native-profiles?\(query)", body: profile.uploadPayload())
    }

    public func deleteBrokerProfile(server: String, updatedMs: String) async throws -> Data {
        guard !server.isEmpty, server.utf16.count <= 127,
              server.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) }),
              let reviewed = Int64(updatedMs), reviewed >= 0, String(reviewed) == updatedMs else {
            throw HubError(status: 400, message: "Invalid profile review")
        }
        return try await authed("DELETE", "/v1/admin/native-profiles/\(Self.component(server))?expected_updated_ms=\(updatedMs)")
    }

    public func operationsJSON(hours: Int) async throws -> Data {
        guard [1, 6, 24, 168].contains(hours) else { throw HubError(status: 400, message: "Invalid speed window") }
        let statusData = try await authed("GET", "/v1/platform/status")
        let speedData = try await authed("GET", "/v1/platform/speed?hours=\(hours)")
        let status = try JSONSerialization.jsonObject(with: statusData)
        let speed = try JSONSerialization.jsonObject(with: speedData)
        return try JSONSerialization.data(withJSONObject: ["status": status, "speed": speed] as [String: Any])
    }

    public func platformBrandsJSON() async throws -> Data { try await authed("GET", "/v1/platform/tenants") }
    public func platformChannelsJSON() async throws -> Data { try await authed("GET", "/v1/platform/channels") }
    private static func platformTarget(_ id: String) throws {
        guard id.range(of: "^[a-z0-9]{2,40}$", options: .regularExpression) != nil else { throw HubError(status: 400, message: "Invalid brand target") }
    }
    private static func platformPayload(_ payload: Data, keys: Set<String>) throws {
        guard payload.count <= 1048576, let fields = try JSONSerialization.jsonObject(with: payload) as? [String: Any], Set(fields.keys) == keys else { throw HubError(status: 400, message: "Review only the accepted platform fields") }
    }
    public func changePlatformBrandJSON(_ id: String?, payload: Data) async throws -> Data {
        try Self.platformPayload(payload, keys: id == nil ? Set(["id", "name", "accent"]) : Set(["status"]))
        if id == nil {
            guard let fields = try JSONSerialization.jsonObject(with: payload) as? [String: Any], let target = fields["id"] as? String else { throw HubError(status: 400, message: "Invalid brand target") }; try Self.platformTarget(target)
        } else if let id { try Self.platformTarget(id) }
        return try await authed(id == nil ? "POST" : "PATCH", "/v1/platform/tenants" + (id.map { "/\($0)" } ?? ""), body: payload, refreshOn401: false)
    }
    public func createPlatformBrandUserJSON(_ tenant: String, payload: Data) async throws -> Data {
        try Self.platformTarget(tenant); try Self.platformPayload(payload, keys: Set(["email", "name", "role"]))
        return try await authed("POST", "/v1/platform/tenants/\(tenant)/users", body: payload, refreshOn401: false)
    }
    public func putPlatformChannelJSON(_ id: Int64, payload: Data) async throws -> Data {
        guard id != 0 else { throw HubError(status: 400, message: "Invalid channel identity") }; try Self.platformPayload(payload, keys: Set(["name", "default_symbol", "dialect", "enabled"]))
        return try await authed("PUT", "/v1/platform/channels/\(id)", body: payload, refreshOn401: false)
    }
    public func importPlatformChannelsJSON(_ payload: Data) async throws -> Data {
        guard payload.count <= 1048576, let rows = try JSONSerialization.jsonObject(with: payload) as? [[String: Any]], !rows.isEmpty,
              rows.allSatisfy({ row in
                  guard Set(row.keys) == Set(["id", "name", "default_symbol", "dialect"]), let number = row["id"] as? NSNumber,
                        CFGetTypeID(number) != CFBooleanGetTypeID(), number.doubleValue.isFinite, number.doubleValue.rounded() == number.doubleValue,
                        abs(number.doubleValue) <= 9007199254740991, number.int64Value != 0 else { return false }; return true
              }) else { throw HubError(status: 400, message: "Review only complete channel import rows") }
        return try await authed("POST", "/v1/platform/channels/import", body: payload, refreshOn401: false)
    }
    public func changePlatformChannelOfferJSON(_ tenant: String, id: Int64, payload: Data?) async throws -> Data {
        try Self.platformTarget(tenant); guard id != 0 else { throw HubError(status: 400, message: "Invalid channel identity") }
        if let payload { try Self.platformPayload(payload, keys: Set(["access", "label"])) }
        return try await authed(payload == nil ? "DELETE" : "PUT", "/v1/platform/tenants/\(tenant)/channels/\(id)", body: payload, refreshOn401: false)
    }

    public func meetupCatalogueJSON(past: Bool) async throws -> Data {
        guard let auth, let authority = await auth.sessionAuthority else { throw HubError.signedOut }
        let venues = try JSONSerialization.jsonObject(with: await authed("GET", "/v1/admin/hubs"))
        let events = try JSONSerialization.jsonObject(with: await authed("GET", "/v1/admin/events?past=\(past)&limit=200"))
        try await auth.requireAuthority(authority)
        return try JSONSerialization.data(withJSONObject: ["hubs": venues, "events": events] as [String: Any])
    }
    public func meetupRsvpsJSON(_ id: Int64) async throws -> Data {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid event identity") }
        return try await authed("GET", "/v1/admin/events/\(id)/rsvps")
    }
    private static func meetupResource(_ kind: String) throws -> String {
        switch kind { case "hub": return "hubs"; case "event": return "events"; default: throw HubError(status: 400, message: "Invalid meetup resource") }
    }
    public func changeMeetupJSON(kind: String, id: Int64?, payload: Data) async throws -> Data {
        let resource = try Self.meetupResource(kind)
        let expected = kind == "hub" ? Set(["name", "city", "address", "description", "members_only"]) : Set(["title", "description", "location", "hub_id", "starts_ms", "ends_ms", "capacity", "members_only"] + (id == nil ? [] : ["status"]))
        guard id.map({ $0 > 0 }) ?? true, payload.count <= 32768,
              let fields = try JSONSerialization.jsonObject(with: payload) as? [String: Any], Set(fields.keys) == expected else { throw HubError(status: 400, message: "Review the complete venue or event fields") }
        return try await authed(id == nil ? "POST" : "PATCH", "/v1/admin/\(resource)" + (id.map { "/\($0)" } ?? ""), body: payload, refreshOn401: false)
    }
    public func deleteMeetupJSON(kind: String, id: Int64) async throws -> Data {
        let resource = try Self.meetupResource(kind)
        guard id > 0 else { throw HubError(status: 400, message: "Invalid meetup identity") }
        return try await authed("DELETE", "/v1/admin/\(resource)/\(id)", refreshOn401: false)
    }

    public func liveCallsJSON(past: Bool) async throws -> Data { try await authed("GET", "/v1/admin/live-calls?past=\(past)") }
    public func changeLiveCallJSON(_ id: Int64?, payload: Data) async throws -> Data {
        let expected = Set(["title", "description", "educator_id", "starts_ms", "duration_min", "join_url", "recording_url", "members_only"] + (id == nil ? [] : ["status"]))
        guard id.map({ $0 > 0 }) ?? true, payload.count <= 32768,
              let fields = try JSONSerialization.jsonObject(with: payload) as? [String: Any], Set(fields.keys) == expected else { throw HubError(status: 400, message: "Review the complete live-call fields") }
        return try await authed(id == nil ? "POST" : "PATCH", "/v1/admin/live-calls" + (id.map { "/\($0)" } ?? ""), body: payload, refreshOn401: false)
    }
    public func deleteLiveCallJSON(_ id: Int64) async throws -> Data {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid live-call identity") }
        return try await authed("DELETE", "/v1/admin/live-calls/\(id)", refreshOn401: false)
    }

    public func memberCommunityJSON(kind: String, id: Int64?, past: Bool) async throws -> Data {
        guard id.map({ $0 > 0 }) ?? true else { throw HubError(status: 400, message: "Invalid community identity.") }
        let path: String
        switch kind {
        case "calls": guard id == nil else { throw HubError(status: 400, message: "Invalid call list.") }; path = "/v1/live-calls?past=\(past)&limit=100"
        case "call": guard let id else { throw HubError(status: 400, message: "Choose a live call.") }; path = "/v1/live-calls/\(id)"
        case "hubs": guard id == nil else { throw HubError(status: 400, message: "Invalid hub list.") }; path = "/v1/hubs"
        case "hub": guard let id else { throw HubError(status: 400, message: "Choose a venue.") }; path = "/v1/hubs/\(id)"
        case "events": path = "/v1/events?past=\(past)&limit=100" + (id.map { "&hub=\($0)" } ?? "")
        case "event": guard let id else { throw HubError(status: 400, message: "Choose an event.") }; path = "/v1/events/\(id)"
        case "rsvps": guard id == nil else { throw HubError(status: 400, message: "Invalid RSVP list.") }; path = "/v1/me/rsvps"
        case "alerts": guard id == nil else { throw HubError(status: 400, message: "Invalid reminder settings.") }; path = "/v1/me/live-alerts"
        default: throw HubError(status: 400, message: "Invalid member community route.")
        }
        return try await authed("GET",path)
    }
    public func memberRsvpJSON(_ id: Int64, going: Bool) async throws -> Data {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid event identity.") }
        return try await authed(going ? "PUT" : "DELETE", "/v1/events/\(id)/rsvp", refreshOn401: false)
    }
    // Price alerts: the member's own, the same list on every device (docs/HUB.md, Price alerts).
    public func memberAlertsJSON() async throws -> Data { try await authed("GET", "/v1/me/alerts") }
    /// A new alert (`id` nil) or an edit, pause or move (a new version).
    public func saveMemberAlertJSON(id: String?, payload: Data) async throws -> Data {
        guard payload.count <= 8192 else { throw HubError(status: 400, message: "The price alert request is too large.") }
        if let id {
            guard !id.isEmpty, id.utf8.count <= 128, let escaped = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) else { throw HubError(status: 400, message: "Invalid price alert identity.") }
            return try await authed("PUT", "/v1/me/alerts/\(escaped)", body: payload, refreshOn401: false)
        }
        return try await authed("POST", "/v1/me/alerts", body: payload, refreshOn401: false)
    }
    public func deleteMemberAlertJSON(id: String) async throws -> Data {
        guard !id.isEmpty, id.utf8.count <= 128, let escaped = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) else { throw HubError(status: 400, message: "Invalid price alert identity.") }
        return try await authed("DELETE", "/v1/me/alerts/\(escaped)", refreshOn401: false)
    }
    /// "This alert fired here": the answer's `notify` says whether this device tells the member.
    public func claimMemberAlertJSON(id: String, payload: Data) async throws -> Data {
        guard !id.isEmpty, id.utf8.count <= 128, let escaped = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) else { throw HubError(status: 400, message: "Invalid price alert identity.") }
        return try await authed("POST", "/v1/me/alerts/\(escaped)/claim", body: payload)
    }

    public func memberLiveAlertsJSON(_ on: Bool) async throws -> Data {
        try await authed("PUT", "/v1/me/live-alerts", body: Data("{\"on\":\(on)}".utf8), refreshOn401: false)
    }

    public func ownTraderProfileJSON() async throws -> Data { try await authed("GET", "/v1/me/trader-profile") }
    public func uploadTraderAvatarJSON(_ id: Int64?, image: TraderAvatar) async throws -> Data {
        guard id.map({ $0 > 0 }) ?? true else { throw HubError(status: 400, message: "Invalid trader identity.") }
        let path = id.map { "/v1/admin/traders/\($0)/avatar" } ?? "/v1/me/trader-profile/avatar"
        return try await authed("PUT", path, body: image.bytes, contentType: image.mime, refreshOn401: false)
    }
    public func traderProfilesJSON() async throws -> Data { try await authed("GET", "/v1/admin/traders") }
    public func updateTraderProfileJSON(_ id: Int64, payload: Data) async throws -> Data {
        guard id > 0, payload.count <= 262144,
              let fields = try JSONSerialization.jsonObject(with: payload) as? [String: Any],
              Set(fields.keys) == Set(["headline", "bio", "specialities", "learning_notes", "path"]) else { throw HubError(status: 400, message: "Review the complete trader profile fields") }
        return try await authed("PATCH", "/v1/admin/traders/\(id)", body: payload, refreshOn401: false)
    }
    public func removeTraderAvatarJSON(_ id: Int64) async throws -> Data {
        guard id > 0 else { throw HubError(status: 400, message: "Invalid trader identity") }
        return try await authed("DELETE", "/v1/admin/traders/\(id)/avatar", refreshOn401: false)
    }

    public func scriptCatalogueJSON(scope: String, query: String) async throws -> Data {
        guard ["all","mine","installed"].contains(scope), query.unicodeScalars.count <= 100 else { throw HubError(status:400,message:"Invalid script search.") }
        return try await authed("GET","/v1/scripts?scope=\(scope)&q=\(Self.component(query))")
    }
    public func scriptDetailJSON(_ id: Int64) async throws -> Data { guard id>0 else {throw HubError(status:400,message:"Invalid script.")};return try await authed("GET","/v1/scripts/\(id)") }
    public func saveScriptJSON(_ id: Int64?, payload: Data) async throws -> Data {
        guard id.map({$0>0}) ?? true, payload.count<=2*1024*1024, let fields=try JSONSerialization.jsonObject(with:payload) as? [String:Any], Set(fields.keys).isSubset(of:["name","description","source","visibility"]) else {throw HubError(status:400,message:"Invalid script fields.")}
        if id == nil { guard fields["name"] is String, fields["source"] is String else {throw HubError(status:400,message:"Script name and source required.")} }
        if let value=fields["source"] {guard let text=value as? String,text.utf8.count<=65536 else {throw HubError(status:400,message:"Invalid script source.")} }
        if let value=fields["name"] {guard let text=value as? String,!text.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty,text.unicodeScalars.count<=60 else {throw HubError(status:400,message:"Invalid script name.")} }
        if let value=fields["description"] {guard let text=value as? String,text.unicodeScalars.count<=500 else {throw HubError(status:400,message:"Invalid script description.")} }
        if let value=fields["visibility"] {guard let text=value as? String,["private","brand","followers","public"].contains(text) else {throw HubError(status:400,message:"Invalid script visibility.")} }
        return try await authed(id == nil ? "POST":"PATCH",id.map{"/v1/scripts/\($0)"} ?? "/v1/scripts",body:payload,refreshOn401:false)
    }
    public func deleteScriptJSON(_ id: Int64) async throws -> Data {guard id>0 else {throw HubError(status:400,message:"Invalid script.")};return try await authed("DELETE","/v1/scripts/\(id)",refreshOn401:false)}
    public func forkScriptJSON(_ id: Int64) async throws -> Data {guard id>0 else {throw HubError(status:400,message:"Invalid script.")};return try await authed("POST","/v1/scripts/\(id)/fork",body:Data("{}".utf8),refreshOn401:false)}
    public func uploadJournalImageJSON(_ entry:Int64,image:JournalScreenshot) async throws -> Data {
        guard entry>0 else {throw HubError(status:400,message:"Invalid Journal entry.")}
        return try journalResponse(await authed("POST","/v1/me/journal/\(entry)/images",body:image.bytes,contentType:image.mime,refreshOn401:false))
    }
    public func journalImageData(_ owner:Int64?,id:Int64) async throws -> JournalScreenshot {
        guard id > 0,owner.map({$0 > 0}) ?? true else {throw HubError(status:400,message:"Invalid Journal image.")}
        let path=owner.map {"/v1/journals/\($0)/images/\(id)"} ?? "/v1/me/journal/images/\(id)"
        return try JournalScreenshot(bytes:await authed("GET",path))
    }

    private func journalResponse(_ data:Data) throws -> Data {
        func normalize(_ value:Any,key:String="") throws -> Any {
            if let rows=value as? [Any] {return try rows.map {try normalize($0)}}
            if let fields=value as? [String:Any] {var result:[String:Any]=[:];for (name,item) in fields {result[name]=try normalize(item,key:name)};return result}
            if ["id","account","ticket","entry_id","before_id","deleted"].contains(key),let number=value as? NSNumber {
                guard CFGetTypeID(number) != CFBooleanGetTypeID(),let exact=Int64(number.stringValue) else {throw HubError(status:0,message:"Invalid journal identity.")};return String(exact)
            }
            return value
        }
        do {return try JSONSerialization.data(withJSONObject:normalize(JSONSerialization.jsonObject(with:data)))}
        catch {throw HubError(status:0,message:"The private journal response could not be read. No request is replayed.")}
    }
    public func readJournalJSON(_ kind:String,id:String,query:String) async throws -> Data {
        let key=Int64(id)
        guard id.isEmpty || (key != nil && key! > 0 && String(key!)==id),query.utf8.count<=4096 else {throw HubError(status:400,message:"Invalid journal identity or filter.")}
        let allowed:Set<String>=["account","from","to","tag","setup","source","before_ms","before_id","limit","tz","by"]
        let items=URLComponents(string:"https://journal.invalid/?\(query)")?.queryItems ?? []
        guard items.allSatisfy({allowed.contains($0.name)}),Set(items.map(\.name)).count==items.count else {throw HubError(status:400,message:"Invalid journal filters.")}
        let path:String
        switch kind {
        case "list":path="/v1/me/journal"
        case "summary":path="/v1/me/journal/summary"
        case "accounts":path="/v1/me/journal/accounts"
        case "shares":path="/v1/me/journal/shares"
        case "entry":guard let key else {throw HubError(status:400,message:"An entry is required.")};path="/v1/me/journal/\(key)"
        case "shared":guard let key else {throw HubError(status:400,message:"An owner is required.")};path="/v1/journals/\(key)"
        default:throw HubError(status:400,message:"Invalid journal read.")
        }
        return try journalResponse(await authed("GET",path+(query.isEmpty ? "":"?\(query)")))
    }
    public func writeJournalJSON(_ kind:String,id:String,payload:Data) async throws -> Data {
        let key=Int64(id)
        guard id.isEmpty || (key != nil && key! > 0 && String(key!)==id),payload.count<=2*1024*1024,let fields=try JSONSerialization.jsonObject(with:payload) as? [String:Any] else {throw HubError(status:400,message:"Invalid journal fields.")}
        let notes:Set<String>=["setup","result","mindset_before","mindset_after","emotions","notes","tags"]
        let trade:Set<String>=["account","symbol","side","lots","open_price","close_price","stop_loss","take_profit","opened_ms","closed_ms","profit","origin"]
        let path:String,method:String,allowed:Set<String>
        switch kind {
        case "create":guard id.isEmpty else {throw HubError(status:400,message:"Create has no existing identity.")};path="/v1/me/journal";method="POST";allowed=notes.union(trade)
        case "edit","delete":guard let key else {throw HubError(status:400,message:"An entry is required.")};path="/v1/me/journal/\(key)";method=kind=="edit" ? "PATCH":"DELETE";allowed=kind=="edit" ? notes.union(trade):[]
        case "removeImage":guard let key else {throw HubError(status:400,message:"An image is required.")};path="/v1/me/journal/images/\(key)";method="DELETE";allowed=[]
        case "balance","removeBalance":guard let key else {throw HubError(status:400,message:"An account is required.")};path="/v1/me/journal/accounts/\(key)";method=kind=="balance" ? "PUT":"DELETE";allowed=kind=="balance" ? ["starting_balance","currency"]:[]
        case "share","unshare":guard let key else {throw HubError(status:400,message:"A member is required.")};path="/v1/me/journal/shares/\(key)";method=kind=="share" ? "PUT":"DELETE";allowed=[]
        default:throw HubError(status:400,message:"Invalid journal write.")
        }
        guard Set(fields.keys).isSubset(of:allowed) else {throw HubError(status:400,message:"Unknown journal fields.")}
        if let value=fields["account"],!(value is NSNull) {guard let number=value as? NSNumber,CFGetTypeID(number) != CFBooleanGetTypeID(),let exact=Int64(number.stringValue),exact>0 else {throw HubError(status:400,message:"Invalid journal account.")}}
        return try journalResponse(await authed(method,path,body:payload,refreshOn401:false))
    }

    private func memberCrmResponse(_ data: Data) throws -> Data {
      do {
        guard var fields=try JSONSerialization.jsonObject(with:data) as? [String:Any] else {throw HubError(status:0,message:"Invalid member response.")}
        func member(_ value: Any) throws -> Any {
            if value is NSNull {return value}
            guard var fields=value as? [String:Any] else {throw HubError(status:0,message:"Invalid member response.")}
            if let number=fields["id"] as? NSNumber {fields["id"]=number.stringValue}
            if let rows=fields["accounts"] as? [[String:Any]] {fields["accounts"]=rows.map { row in var copy=row;for key in ["id","user_id","login"] {if let number=copy[key] as? NSNumber {copy[key]=number.stringValue}};return copy}}
            return fields
        }
        if let rows=fields["members"] as? [Any] {fields["members"]=try rows.map(member)}
        for key in ["member","user"] {if let value=fields[key] {fields[key]=try member(value)}}
        return try JSONSerialization.data(withJSONObject:fields)
      } catch {
        throw HubError(status:0,message:"The member response could not be read. Read the current roster; no request is replayed.")
      }
    }

    public func memberCrmListJSON(_ query: String) async throws -> Data {
        try memberCrmResponse(await authed("GET","/v1/admin/members?q=\(Self.component(query))"))
    }
    public func saveMemberCrmJSON(_ id: Int64?, payload: Data) async throws -> Data {
        guard id==nil || id!>0,payload.count<=2*1024*1024,let fields=try JSONSerialization.jsonObject(with:payload) as? [String:Any] else {throw HubError(status:400,message:"Invalid member fields.")}
        let allowed:Set<String>=id==nil ? ["name","email","whatsapp","telegram","accounts"] : ["name","whatsapp","telegram"]
        guard Set(fields.keys).isSubset(of:allowed),let name=fields["name"] as? String,!name.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty else {throw HubError(status:400,message:"A member name is required.")}
        for key in ["email","whatsapp","telegram"] {if let value=fields[key],!(value is String) {throw HubError(status:400,message:"Invalid member contact.")}}
        func positive(_ value:Any)->Bool {guard let number=value as? NSNumber,CFGetTypeID(number) != CFBooleanGetTypeID(),let exact=Int64(number.stringValue) else {return false};return exact>0}
        if let value=fields["accounts"] {guard let rows=value as? [Any],rows.allSatisfy(positive) else {throw HubError(status:400,message:"Invalid account identities.")}}
        let path=id.map {"/v1/admin/members/\($0)"} ?? "/v1/admin/members"
        return try memberCrmResponse(await authed(id==nil ? "POST":"PATCH",path,body:payload,refreshOn401:false))
    }
    public func memberCrmTransitionJSON(_ id:Int64,action:String) async throws -> Data {
        guard id>0,["remove","restore"].contains(action) else {throw HubError(status:400,message:"Invalid member action.")}
        return try await authed("POST","/v1/admin/members/\(id)/\(action)",body:Data("{}".utf8),refreshOn401:false)
    }

    private func scriptPlainText(_ value: String) -> Bool {
        value.unicodeScalars.count <= 40 && !value.unicodeScalars.contains {
            CharacterSet.controlCharacters.contains($0) || [0x200e,0x200f].contains(Int($0.value)) || (0x202a...0x202e).contains(Int($0.value)) || (0x2066...0x2069).contains(Int($0.value))
        }
    }
    public func installScriptJSON(_ id: Int64,payload:Data) async throws -> Data {
        guard id>0,payload.count<=32768,let fields=try JSONSerialization.jsonObject(with:payload) as? [String:Any],Set(fields.keys)==["inputs"],let inputs=fields["inputs"] as? [String:Any],inputs.count<=32,try JSONSerialization.data(withJSONObject:inputs).count<=4096 else {throw HubError(status:400,message:"Invalid script inputs.")}
        for (key,value) in inputs {guard scriptPlainText(key) else {throw HubError(status:400,message:"Invalid script input name.")};if let text=value as? String {guard scriptPlainText(text) else {throw HubError(status:400,message:"Invalid script input text.")}} else {guard let number=value as? NSNumber,number.doubleValue.isFinite else {throw HubError(status:400,message:"Invalid script input value.")}} }
        return try await authed("PUT","/v1/scripts/\(id)/install",body:payload,refreshOn401:false)
    }
    public func uninstallScriptJSON(_ id: Int64) async throws -> Data {guard id>0 else {throw HubError(status:400,message:"Invalid script.")};return try await authed("DELETE","/v1/scripts/\(id)/install",refreshOn401:false)}

    public func auditJSON(before: String, scope: String) async throws -> Data {
        guard before.isEmpty || (Int64(before).map { $0 > 0 && String($0) == before } == true) else { throw HubError(status: 400, message: "Invalid audit cursor") }
        guard scope == "brand" || scope == "platform" else { throw HubError(status: 400, message: "Invalid audit scope") }
        let path = scope == "platform" ? "/v1/platform/audit" : "/v1/admin/audit"
        return try await authed("GET", path + "?limit=100" + (before.isEmpty ? "" : "&before=\(before)"))
    }

    public func roles() async throws -> [HubRole] { try (decode(try await authed("GET", "/v1/admin/roles")) as HubRolesEnvelope).roles }
    public func rolesJSON() async throws -> Data { try await authed("GET", "/v1/admin/roles") }

    public func changeRole(operation: String, key: String, payload: String) async throws {
        guard key.range(of: "^[a-z0-9_]{2,40}$", options: .regularExpression) != nil,
              payload.utf8.count <= 16000, let body = payload.data(using: .utf8),
              let fields = try JSONSerialization.jsonObject(with: body) as? [String: Any] else { throw HubError(status: 400, message: "Invalid role request") }
        let method: String
        switch operation { case "create": method = "POST"; case "update": method = "PATCH"; case "delete": method = "DELETE"; default: throw HubError(status: 400, message: "Invalid role operation") }
        if operation == "create", fields["key"] as? String != key { throw HubError(status: 400, message: "Role key mismatch") }
        let path = operation == "create" ? "/v1/admin/roles" : "/v1/admin/roles/\(key)"
        _ = try await authed(method, path, body: body)
    }

    public func setRole(user: Int64, role: String) async throws {
        _ = try await authed("PUT", "/v1/admin/users/\(user)/role", body: try Self.json(["role": role]))
    }

    public func grants(user: Int64) async throws -> [HubGrant] {
        try (decode(try await authed("GET", "/v1/admin/users/\(user)/grants")) as HubGrantsEnvelope).grants
    }
    public func grantsJSON(user: Int64) async throws -> Data { try await authed("GET", "/v1/admin/users/\(user)/grants") }
    public func channelOffersJSON() async throws -> Data { try await authed("GET", "/v1/admin/channels") }

    public func setGrant(user: Int64, channel: Int64, allow: Bool) async throws {
        _ = try await authed("PUT", "/v1/admin/users/\(user)/grants/\(channel)", body: try JSONSerialization.data(withJSONObject: ["allow": allow]))
    }

    public func removeGrant(user: Int64, channel: Int64) async throws {
        _ = try await authed("DELETE", "/v1/admin/users/\(user)/grants/\(channel)")
    }

    public func adminAccounts() async throws -> [HubAccount] {
        try (decode(try await authed("GET", "/v1/admin/accounts")) as HubAccountsEnvelope).accounts
    }

    public func adminChannels() async throws -> [HubOffer] {
        try (decode(try await authed("GET", "/v1/admin/channels")) as HubOffersEnvelope).channels
    }

    public func audit(before: Int64? = nil, limit: Int = 100) async throws -> [HubAuditRow] {
        var q = "?limit=\(limit)"
        if let before { q += "&before=\(before)" }
        return try (decode(try await authed("GET", "/v1/admin/audit\(q)")) as HubAuditEnvelope).audit
    }

    /// Name, accent (#rrggbb) and whether sign-up is open; nil leaves a field as it is.
    public func updateBranding(name: String? = nil, accent: String? = nil, registration: String? = nil) async throws {
        var body: [String: String] = [:]
        if let name { body["name"] = name }
        if let accent { body["accent"] = accent }
        if let registration { body["registration"] = registration }
        _ = try await authed("PATCH", "/v1/admin/branding", body: try Self.json(body))
    }

    public func updateBrandingJSON(name: String, accent: String) async throws -> Data {
        try await authed("PATCH", "/v1/admin/branding", body: try Self.json(["name": name, "accent": accent]))
    }

    /// A PNG, JPEG or WebP of 256 KB or less.
    public func putLogo(_ image: Data, contentType: String) async throws {
        _ = try await authed("PUT", "/v1/admin/branding/logo", body: image, contentType: contentType)
    }

    // MARK: - plumbing

    static func component(_ s: String) -> String {
        s.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? s
    }

    static func json(_ object: [String: Any]) throws -> Data {
        try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    }

    func request(_ method: String, _ path: String, body: Data?, token: String?, contentType: String, acting: String? = nil) -> URLRequest {
        var r = URLRequest(url: URL(string: baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + path)!)
        r.httpMethod = method
        if path.hasPrefix("/v1/me/journal") || path.hasPrefix("/v1/journals/") {
            r.cachePolicy = .reloadIgnoringLocalCacheData
            r.setValue("no-cache, no-store", forHTTPHeaderField:"Cache-Control")
        }
        if let token { r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        // Staff of the platform working in another brand; the hub checks they may.
        if let acting { r.setValue(acting, forHTTPHeaderField: "X-Tenant") }
        if let body {
            r.httpBody = body
            r.setValue(contentType, forHTTPHeaderField: "Content-Type")
        }
        return r
    }

    private func check(_ data: Data, _ status: Int) throws -> Data {
        guard (200..<300).contains(status) else { throw HubError.parse(status: status, body: data) }
        return data
    }

    private func send(_ method: String, _ path: String, json: [String: String]? = nil) async throws -> Data {
        let body = try json.map { try Self.json($0) }
        let (data, status) = try await transport.send(request(method, path, body: body, token: nil, contentType: "application/json"))
        return try check(data, status)
    }

    /// Something anyone may read.
    func openGet(_ path: String) async throws -> Data { try await send("GET", path) }

    /// A signed-in call. A 401 means the access token was refused: refresh
    /// once (sharing any refresh already in flight) and try again. A second
    /// 401 ends the session.
    func authed(_ method: String, _ path: String, body: Data? = nil, contentType: String = "application/json", refreshOn401: Bool = true, acting: String? = nil) async throws -> Data {
        guard let auth else { throw HubError.signedOut }
        guard let authority = await auth.sessionAuthority else { throw HubError.signedOut }
        let token = try await auth.accessToken()
        try await auth.requireAuthority(authority)
        let (data, status) = try await transport.send(request(method, path, body: body, token: token, contentType: contentType, acting: acting))
        try await auth.requireAuthority(authority)
        guard status == 401 && refreshOn401 else { return try check(data, status) }
        let fresh = try await auth.forceRefresh(stale: token)
        try await auth.requireAuthority(authority)
        let (again, againStatus) = try await transport.send(request(method, path, body: body, token: fresh, contentType: contentType, acting: acting))
        try await auth.requireAuthority(authority)
        if againStatus == 401 { await auth.endSession(authority: authority, reason: "Your session ended. Sign in again.") }
        return try check(again, againStatus)
    }

    private func decode<T: Decodable>(_ data: Data) throws -> T {
        try JSONDecoder().decode(T.self, from: data)
    }
}
