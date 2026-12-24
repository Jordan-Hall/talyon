import Foundation

// Everything a brand's team and the platform's owner manage (`/v1/admin/*`,
// `/v1/platform/*`; web/src/api/admin.ts and web/src/pages/crm.tsx). The hub
// checks the role again on every call.

/// The hub, in this brand or, for the platform's own team, in another.
public struct AdminDesk {
    public let hub: HubClient
    /// Nil in your own brand.
    public let tenant: String?
    public init(_ hub: HubClient, tenant: String? = nil) { self.hub = hub; self.tenant = tenant }

    private func scope(_ path: String) -> String? { path.hasPrefix("/v1/admin/") || path == "/v1/me/capabilities" ? tenant : nil }

    func data(_ path: String) async throws -> Data { try await hub.authed("GET", path, acting: scope(path)) }
    func read(_ path: String) async throws -> JSONDoc { try RawJSON.object(try await data(path)) }
    /// A change is sent once: a refused sign-in never sends it again by itself.
    @discardableResult
    func change(_ method: String, _ path: String, _ body: JSONDoc? = nil) async throws -> JSONDoc {
        let sent: Data? = try body.map { try RawJSON.data($0) } ?? (method == "DELETE" ? nil : Data("{}".utf8))
        let reply = try await hub.authed(method, path, body: sent, refreshOn401: false, acting: scope(path))
        return (try? RawJSON.object(reply)) ?? [:]
    }
    func upload(_ path: String, _ bytes: Data, _ type: String) async throws {
        _ = try await hub.authed("PUT", path, body: bytes, contentType: type, refreshOn401: false, acting: scope(path))
    }
    static func part(_ text: String) -> String { HubClient.component(text) }
}

/// Words for the powers a role can have.
public enum PowerWords {
    public static func label(_ power: String) -> String {
        [
            "users.view": "See members and users", "users.manage": "Add and change members and users", "users.promote": "Change people\u{2019}s roles",
            "roles.manage": "Make and change roles", "accounts.view": "See MT5 accounts", "channels.grant": "Give people channels", "channels.label": "Rename channels",
            "channels.trailing": "Allow trailing stops by channel", "channels.manage": "Run every signal channel", "channels.offer": "Offer channels to brands",
            "profiles.manage": "Manage broker profiles", "live.manage": "Schedule live calls", "events.manage": "Run hubs and events", "traders.manage": "Edit trader profiles",
            "branding.manage": "Change branding and the bot", "audit.view": "Read the audit log", "audit.view_all": "Read every brand\u{2019}s log", "tenants.manage": "Manage every brand",
            "sessions.revoke": "Sign people out", "push.manage": "Manage devices for messages", "signals.view_all": "See every signal", "app.test_builds": "Get test versions of the app",
        ][power] ?? power.replacingOccurrences(of: ".", with: " ").replacingOccurrences(of: "_", with: " ")
    }
    static let platformOnly: Set<String> = ["tenants.manage", "channels.offer", "channels.manage", "audit.view_all"]
    /// Nobody can hand out a power they do not have.
    public static func offered(_ held: Set<String>, platform: Bool) -> [String] { held.filter { platform || !platformOnly.contains($0) }.sorted { label($0) < label($1) } }
}

public struct AdminBrand: Equatable, Identifiable {
    public static let switches: [(key: String, label: String)] = [
        ("providers_can_share", "Traders can share charts"), ("members_can_share", "Members can share charts"), ("live_streaming", "Live chart sharing"), ("copy_markup", "Copying drawings"),
        ("public_scripts", "Script marketplace"), ("journal", "Journal"), ("live_calls", "Live calls"), ("hubs_and_events", "Hubs and events"), ("trader_profiles", "Trader profiles"),
        ("orderflow", "Order flow"), ("orderflow_gold_hub", "Gold order flow from the hub"),
    ]
    public var id, name, accent, status, registration: String
    public var platform: Bool
    public var on: Set<String>
    public var channels: [String]

    init(_ d: JSONDoc, channels: [String] = []) {
        id = Doc.str(d["id"]); name = Doc.str(d["name"]); accent = Doc.str(d["accent"]); status = Doc.str(d["status"]); registration = Doc.str(d["registration"])
        platform = Doc.isTrue(d["platform"]); on = Set(Doc.obj(d["switches"]).filter { Doc.isTrue($0.value) }.keys); self.channels = channels
    }
    public var active: Bool { status == "active" }
    /// A colour as the server takes it.
    public static func colour(_ text: String) -> Bool { text.range(of: "^#[0-9a-fA-F]{6}$", options: .regularExpression) != nil }
    public static func idFrom(_ name: String) -> String { String(name.lowercased().unicodeScalars.filter { ("a"..."z").contains($0) || ("0"..."9").contains($0) }.map { Character($0) }.prefix(40)) }
    public static func idValid(_ id: String) -> Bool { id.range(of: "^[a-z0-9]{2,40}$", options: .regularExpression) != nil }
}

/// Who is signed in, what they may do, and in which brand.
public struct AdminPowers: Equatable {
    public var held: Set<String>
    public var owner, otherBrands: Bool
    public var brand: AdminBrand
    public func can(_ power: String) -> Bool { held.contains(power) }
}

// MARK: - people

public struct AdminMember: Equatable, Identifiable {
    public var id: Int64
    public var name, email, whatsapp, telegram, state: String
    public var logins: [String]
    public var receives, linked: Bool
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); name = Doc.str(d["name"]); email = Doc.str(d["email"]); whatsapp = Doc.str(d["whatsapp"]); telegram = Doc.str(d["telegram"]); state = Doc.str(d["member_status"])
        logins = Doc.docs(d["accounts"]).map { String(Doc.ms($0["login"])) }; receives = Doc.isTrue(d["entitled"]); linked = Doc.isTrue(d["telegram_linked"])
    }
    public var removed: Bool { state == "removed" }

    /// MT5 numbers typed with spaces or commas between.
    public static func numbers(_ text: String) throws -> [Int64] {
        try text.split { $0 == "," || $0.isWhitespace }.map {
            guard let n = Int64($0), n > 0, String(n) == $0 else { throw ConnectionProblem("\u{201C}\($0)\u{201D} is not an MT5 account number.") }
            return n
        }
    }
}

public struct AdminUser: Equatable, Identifiable {
    public var id: Int64
    public var name, email, role, roleName, status: String
    public var trader: Bool
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); name = Doc.str(d["name"]); email = Doc.str(d["email"]); role = Doc.str(d["role"]); roleName = Doc.str(d["role_name"]); status = Doc.str(d["status"]); trader = Doc.isTrue(d["provider"])
    }
    public var title: String { name.isEmpty ? email : name }
    public var active: Bool { status == "active" }
}

public struct AdminDevice: Equatable, Identifiable {
    public var id: Int64
    public var kind: String
    public var addedMs: Int64
    init(_ d: JSONDoc) { id = Doc.ms(d["id"]); kind = Doc.str(d["kind"]); addedMs = Doc.ms(d["created_ms"]) }
}

/// What one person gets of each channel.
public struct ChannelAccess: Equatable {
    public var given: [Int64: Bool]
    public var receives: Set<Int64>
    init(_ d: JSONDoc) {
        given = Dictionary(Doc.docs(d["grants"]).map { (Doc.ms($0["channel_id"]), Doc.isTrue($0["allow"])) }, uniquingKeysWith: { $1 })
        receives = Set(RawJSON.list(d["entitled_channels"]).map { Doc.ms($0) })
    }
}

public struct AdminOffer: Equatable, Identifiable {
    public var id: Int64
    public var name, label, symbol: String
    public var live, trailing: Bool
    init(_ d: JSONDoc) {
        id = Doc.ms(d["channel_id"]); name = Doc.str(d["name"]); label = Doc.str(d["label"]); symbol = Doc.str(d["default_symbol"]); live = Doc.isTrue(d["live"]); trailing = !Doc.isFalse(d["trailing_allowed"])
    }
    public var title: String { label.isEmpty ? name : label }
}

extension AdminDesk {
    public func powers() async throws -> AdminPowers {
        let d = try await read("/v1/me/capabilities")
        return AdminPowers(held: Set(Doc.words(d["capabilities"])), owner: Doc.isTrue(d["owner"]), otherBrands: Doc.isTrue(d["acts_on_other_brands"]), brand: AdminBrand(Doc.obj(d["tenant"])))
    }
    public func members(_ find: String) async throws -> [AdminMember] { Doc.docs(try await read("/v1/admin/members?q=\(Self.part(find))")["members"]).map(AdminMember.init) }
    /// Gives the password to pass on, when the server made one.
    public func addMember(name: String, email: String, whatsapp: String, telegram: String, accounts: String) async throws -> String? {
        let body: JSONDoc = ["name": name.trimmed, "email": email.trimmed, "whatsapp": whatsapp.trimmed, "telegram": telegram.trimmed, "accounts": try AdminMember.numbers(accounts)]
        return RawJSON.text(try await change("POST", "/v1/admin/members", body)["temporary_password"])
    }
    public func changeMember(_ id: Int64, name: String, whatsapp: String, telegram: String) async throws {
        try await change("PATCH", "/v1/admin/members/\(id)", ["name": name.trimmed, "whatsapp": whatsapp.trimmed, "telegram": telegram.trimmed])
    }
    public func setMember(_ id: Int64, removed: Bool) async throws { try await change("POST", "/v1/admin/members/\(id)/\(removed ? "remove" : "restore")") }

    public func users(_ find: String) async throws -> [AdminUser] { Doc.docs(try await read("/v1/admin/users?q=\(Self.part(find))")["users"]).map(AdminUser.init) }
    public func addUser(name: String, email: String, telegram: String, role: String) async throws -> String? {
        RawJSON.text(try await change("POST", "/v1/admin/users", ["name": name.trimmed, "email": email.trimmed, "telegram": telegram.trimmed, "role": role])["temporary_password"])
    }
    public func setRole(_ user: Int64, _ role: String) async throws { try await change("PUT", "/v1/admin/users/\(user)/role", ["role": role]) }
    public func setTrader(_ user: Int64, _ on: Bool) async throws { try await change("PATCH", "/v1/admin/users/\(user)", ["provider": on]) }
    public func setActive(_ user: Int64, _ on: Bool) async throws { try await change("PATCH", "/v1/admin/users/\(user)", ["status": on ? "active" : "disabled"]) }
    public func sendReset(_ user: Int64) async throws { try await change("POST", "/v1/admin/users/\(user)/send-reset") }
    public func resetTwoStep(_ user: Int64) async throws { try await change("POST", "/v1/admin/users/\(user)/reset-2fa") }
    public func signOut(_ user: Int64) async throws { try await change("POST", "/v1/admin/users/\(user)/sessions/revoke") }
    public func userData(_ user: Int64) async throws -> Data { try await data("/v1/admin/users/\(user)/data") }
    public func erase(_ user: Int64) async throws { try await change("POST", "/v1/admin/users/\(user)/erase", ["confirm": "ERASE"]) }
    public func devices(_ user: Int64) async throws -> [AdminDevice] { Doc.docs(try await read("/v1/admin/users/\(user)/devices")["devices"]).map(AdminDevice.init) }
    public func removeDevice(_ user: Int64, _ device: Int64) async throws { try await change("DELETE", "/v1/admin/users/\(user)/devices/\(device)") }
    public func access(_ user: Int64) async throws -> ChannelAccess { ChannelAccess(try await read("/v1/admin/users/\(user)/grants")) }
    /// Given, refused outright, or (nil) neither.
    public func setAccess(_ user: Int64, _ channel: Int64, _ allow: Bool?) async throws {
        let path = "/v1/admin/users/\(user)/grants/\(channel)"
        if let allow { try await change("PUT", path, ["allow": allow]) } else { try await change("DELETE", path) }
    }
    /// A month's order-flow use for each member, as a table file.
    public func orderFlowUse(_ month: String) async throws -> Data {
        guard month.range(of: "^\\d{4}-(0[1-9]|1[0-2])$", options: .regularExpression) != nil else { throw ConnectionProblem("Choose a month.") }
        return try await data("/v1/admin/orderflow/usage?month=\(month)")
    }

    public func roles() async throws -> [HubRole] { try JSONDecoder().decode(HubRolesEnvelope.self, from: try await data("/v1/admin/roles")).roles }
    public func addRole(key: String, name: String, powers: Set<String>) async throws {
        guard key.range(of: "^[a-z0-9_]{2,40}$", options: .regularExpression) != nil else { throw ConnectionProblem("The key is 2 to 40 small letters, digits or underscores.") }
        try await change("POST", "/v1/admin/roles", ["key": key, "name": name.trimmed, "capabilities": powers.sorted()])
    }
    /// The sign-up role's powers are fixed, so only its name is sent.
    public func changeRole(_ role: HubRole, name: String, powers: Set<String>) async throws {
        var body: JSONDoc = ["name": name.trimmed]
        if !(role.key == "customer" && role.builtin) { body["capabilities"] = powers.sorted() }
        try await change("PATCH", "/v1/admin/roles/\(Self.part(role.key))", body)
    }
    public func removeRole(_ key: String) async throws { try await change("DELETE", "/v1/admin/roles/\(Self.part(key))") }

    // Broker.
    public func accounts() async throws -> [HubAccount] { try JSONDecoder().decode(HubAccountsEnvelope.self, from: try await data("/v1/admin/accounts")).accounts }
    public func offers() async throws -> [AdminOffer] { Doc.docs(try await read("/v1/admin/channels")["channels"]).map(AdminOffer.init) }
    public func nameChannel(_ id: Int64, _ label: String) async throws { try await change("PUT", "/v1/admin/channels/\(id)", ["label": label.trimmed]) }
    public func setTrailing(_ id: Int64, _ on: Bool) async throws { try await change("PUT", "/v1/admin/channels/\(id)/trailing", ["trailing_allowed": on]) }
    public func profiles() async throws -> [AdminProfile] { Doc.docs(try await read("/v1/admin/native-profiles")["profiles"]).map(AdminProfile.init) }
    /// `replacing` is when the one it takes over was last changed; nil for a new server.
    public func addProfile(_ profile: NativeProfileImport, replacing: Int64?) async throws {
        let guarded = replacing.map { "expected_updated_ms=\($0)" } ?? "expect_absent=true"
        _ = try await hub.authed("POST", "/v1/admin/native-profiles?\(guarded)", body: try profile.uploadPayload(), refreshOn401: false, acting: tenant)
    }
    public func removeProfile(_ p: AdminProfile) async throws { try await change("DELETE", "/v1/admin/native-profiles/\(Self.part(p.server))?expected_updated_ms=\(p.updatedMs)") }
}

public struct AdminProfile: Equatable, Identifiable {
    public var server, broker: String
    public var updatedMs, updatedBy: Int64
    public var id: String { server }
    init(_ d: JSONDoc) { server = Doc.str(d["server"]); broker = Doc.str(d["broker"]); updatedMs = Doc.ms(d["updated_ms"]); updatedBy = Doc.ms(d["updated_by"]) }
}

extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

// MARK: - community

/// A live call as it is typed.
public struct CallForm: Equatable {
    public var title = "", about = "", join = "", recording = ""
    public var educator: Int64?
    public var starts = Date().addingTimeInterval(86_400)
    public var minutes = 60.0
    public var membersOnly = true, cancelled = false
    public init() {}
    public init(_ c: LiveCall) {
        title = c.title; about = c.about; join = c.joinText; recording = c.recordingText; educator = c.educatorId
        starts = DayWords.date(c.startsMs); minutes = Double(c.minutes); membersOnly = c.membersOnly; cancelled = c.status == "cancelled"
    }
    public func body(new: Bool) throws -> JSONDoc {
        guard !title.trimmed.isEmpty else { throw ConnectionProblem("Give the call a title.") }
        guard minutes >= 1, minutes == minutes.rounded(), minutes <= 1440 else { throw ConnectionProblem("The length is whole minutes, 1 or more.") }
        for link in [join, recording] where !link.trimmed.isEmpty && WebLink.url(link) == nil { throw ConnectionProblem("A link starts with https://.") }
        var d: JSONDoc = ["title": title.trimmed, "description": about, "educator_id": Doc.orNull(educator), "starts_ms": DayWords.ms(starts), "duration_min": Int(minutes),
                          "join_url": join.trimmed, "recording_url": recording.trimmed, "members_only": membersOnly]
        if !new { d["status"] = cancelled ? "cancelled" : "scheduled" }
        return d
    }
}

public struct PlaceForm: Equatable {
    public var name = "", city = "", address = "", about = ""
    public var membersOnly = true
    public init() {}
    public init(_ p: MeetPlace) { name = p.name; city = p.city; address = p.address; about = p.about; membersOnly = p.membersOnly }
    public func body() throws -> JSONDoc {
        guard !name.trimmed.isEmpty else { throw ConnectionProblem("Give the hub a name.") }
        return ["name": name.trimmed, "city": city.trimmed, "address": address.trimmed, "description": about, "members_only": membersOnly]
    }
}

public struct EventForm: Equatable {
    public enum Repeat: String, CaseIterable, Equatable { case never = "Does not repeat", weekly = "Every week", monthly = "Every month" }
    public static let mostDates = 52

    public var title = "", about = "", location = "", join = ""
    public var online = false, membersOnly = true, cancelled = false, wholeSeries = false
    public var place: Int64?
    public var starts = Date().addingTimeInterval(86_400), ends = Date().addingTimeInterval(90_000)
    /// Zero for no limit.
    public var capacity = 0.0
    public var closes = false
    public var closesHours = 24.0
    public var repeats = Repeat.never
    public var dates = 4.0
    public var inSeries = false

    public init() {}
    public init(_ e: MeetEvent, cutoffMinutes: Int?, inSeries: Bool) {
        title = e.title; about = e.about; location = e.location; join = e.joinText; online = e.online; membersOnly = e.membersOnly; cancelled = e.cancelled
        place = e.place?.id; starts = DayWords.date(e.startsMs); ends = DayWords.date(e.endsMs); capacity = Double(e.capacity ?? 0)
        closes = cutoffMinutes != nil; closesHours = Double(cutoffMinutes ?? 1440) / 60; self.inSeries = inSeries
    }

    public func body(new: Bool, calendar: Calendar = .current) throws -> JSONDoc {
        guard !title.trimmed.isEmpty else { throw ConnectionProblem("Give the event a title.") }
        guard ends > starts else { throw ConnectionProblem("The event must end after it starts.") }
        if online, !join.trimmed.hasPrefix("https://") || WebLink.url(join) == nil { throw ConnectionProblem("An online event needs a join link starting https://.") }
        guard capacity >= 0, capacity == capacity.rounded(), capacity <= 1_000_000 else { throw ConnectionProblem("Places is a whole number, or 0 for no limit.") }
        if closes, !(closesHours >= 0 && closesHours <= 8760) { throw ConnectionProblem("Bookings close 0 to 8760 hours before the start.") }
        var d: JSONDoc = ["title": title.trimmed, "description": about, "kind": online ? "online" : "in_person", "location": online ? "" : location.trimmed,
                          "hub_id": Doc.orNull(online ? nil : place), "join_url": online ? join.trimmed : "", "starts_ms": DayWords.ms(starts), "ends_ms": DayWords.ms(ends),
                          "capacity": Doc.orNull(capacity > 0 ? Int(capacity) : nil), "cutoff_min": Doc.orNull(closes ? Int((closesHours * 60).rounded()) : nil), "members_only": membersOnly]
        if !new {
            d["status"] = cancelled ? "cancelled" : "scheduled"
            if wholeSeries { d["series"] = true }
        } else if repeats != .never {
            guard dates == dates.rounded(), dates >= 2, dates <= Double(Self.mostDates) else { throw ConnectionProblem("Choose 2 to \(Self.mostDates) dates in all.") }
            d["repeat"] = ["every": repeats == .weekly ? "week" : "month", "count": Int(dates), "starts_ms": Self.later(starts, repeats, Int(dates), calendar).map { DayWords.ms($0) }] as JSONDoc
        }
        return d
    }

    /// The later dates, at the same time of day. A month without the date is skipped.
    static func later(_ first: Date, _ every: Repeat, _ count: Int, _ calendar: Calendar) -> [Date] {
        var out: [Date] = []
        let day = calendar.component(.day, from: first)
        for i in 1..<max(2, count * 3) where out.count < count - 1 {
            guard let next = calendar.date(byAdding: every == .weekly ? .day : .month, value: every == .weekly ? 7 * i : i, to: first) else { continue }
            if every == .weekly || calendar.component(.day, from: next) == day { out.append(next) }
        }
        return out
    }
}

/// An event as the team sees it, with what members are not told.
public struct AdminEvent: Equatable, Identifiable {
    public var event: MeetEvent
    public var cutoffMinutes: Int?
    public var inSeries: Bool
    public var id: Int64 { event.id }
    init(_ d: JSONDoc) { event = MeetEvent(d); cutoffMinutes = Doc.maybe(d["cutoff_min"]); inSeries = Doc.has(d, "series_id") }
}

public struct Attendees: Equatable {
    public struct Person: Equatable, Identifiable {
        public var id: Int64
        public var name: String
        public var waiting, came: Bool
        public var position: Int?
        public var words: String { waiting ? "\u{25CB} Waiting, number \(position.map(String.init) ?? "?")" : came ? "\u{2713} Booked, came" : "\u{25CF} Booked" }
    }
    public var people: [Person]
    public var booked, waiting, came: Int
    init(_ d: JSONDoc) {
        people = Doc.docs(d["attendees"]).map { p in
            let id = Doc.ms(p["user_id"]), name = Doc.str(p["name"])
            return Person(id: id, name: name.isEmpty ? "Member \(id)" : name, waiting: Doc.str(p["state"]) == "waiting", came: Doc.isTrue(p["attended"]), position: Doc.maybe(p["position"]))
        }
        booked = Doc.count(d["booked"]); waiting = Doc.count(d["waiting"]); came = Doc.count(d["attended"])
        // An older server lists only who is going.
        let going = Doc.docs(d["going"])
        if people.isEmpty, !going.isEmpty {
            people = going.map { p in
                let id = Doc.ms(p["id"]), name = Doc.str(p["name"])
                return Person(id: id, name: name.isEmpty ? "Member \(id)" : name, waiting: false, came: false, position: nil)
            }
            booked = people.count
        }
    }
}

public struct AdminCourse: Equatable, Identifiable {
    public var id, title: String
    public var lessons: Int
    public var published: Bool
}
public struct CourseForm: Equatable {
    public var id = "", title = "", summary = "", lesson = "", text = "", video = ""
    public var published = true
    public init() {}
    public func body() throws -> JSONDoc {
        let slug = String(id.trimmed.lowercased().map { ($0.isASCII && ($0.isLetter || $0.isNumber)) || $0 == "-" || $0 == "_" ? $0 : "-" })
        guard !slug.isEmpty, !title.trimmed.isEmpty else { throw ConnectionProblem("Give the course an ID and a title.") }
        guard !text.trimmed.isEmpty else { throw ConnectionProblem("Write the lesson first.") }
        if !video.trimmed.isEmpty, WebLink.url(video)?.scheme?.lowercased() != "https" { throw ConnectionProblem("The video link starts with https://.") }
        let lessonDoc: JSONDoc = ["id": "custom:\(slug):l1", "title": lesson.trimmed.isEmpty ? title.trimmed : lesson.trimmed, "minutes": 8, "summary": summary.trimmed, "body": text.trimmed,
                                  "video_url": video.trimmed, "key_takeaways": [String]()]
        return ["id": slug, "title": title.trimmed, "summary": summary.trimmed, "published": published, "lessons": [lessonDoc]]
    }
}
public struct TrainingHolds: Equatable {
    public struct Hold: Equatable, Identifiable { public var id: Int64, name: String, email: String, reasons: [String] }
    public var cleared, held: Int
    public var holds: [Hold]
}

extension AdminDesk {
    public func calls(past: Bool) async throws -> [LiveCall] { Doc.docs(try await read("/v1/admin/live-calls?past=\(past)")["sessions"]).map(LiveCall.init) }
    public func saveCall(_ id: Int64?, _ form: CallForm) async throws { try await change(id == nil ? "POST" : "PATCH", "/v1/admin/live-calls" + (id.map { "/\($0)" } ?? ""), try form.body(new: id == nil)) }
    public func removeCall(_ id: Int64) async throws { try await change("DELETE", "/v1/admin/live-calls/\(id)") }

    public func places() async throws -> [MeetPlace] { Doc.docs(try await read("/v1/admin/hubs")["hubs"]).map(MeetPlace.init) }
    public func savePlace(_ id: Int64?, _ form: PlaceForm) async throws { try await change(id == nil ? "POST" : "PATCH", "/v1/admin/hubs" + (id.map { "/\($0)" } ?? ""), try form.body()) }
    public func removePlace(_ id: Int64) async throws { try await change("DELETE", "/v1/admin/hubs/\(id)") }
    public func events(past: Bool) async throws -> [AdminEvent] { Doc.docs(try await read("/v1/admin/events?past=\(past)")["events"]).map(AdminEvent.init) }
    public func saveEvent(_ id: Int64?, _ form: EventForm) async throws { try await change(id == nil ? "POST" : "PATCH", "/v1/admin/events" + (id.map { "/\($0)" } ?? ""), try form.body(new: id == nil)) }
    public func removeEvent(_ id: Int64) async throws { try await change("DELETE", "/v1/admin/events/\(id)") }
    public func attendees(_ id: Int64) async throws -> Attendees { Attendees(try await read("/v1/admin/events/\(id)/rsvps")) }
    public func attendeesFile(_ id: Int64) async throws -> Data { try await data("/v1/admin/events/\(id)/attendees.csv") }
    public func checkIn(_ id: Int64, _ person: Int64, _ came: Bool) async throws { try await change("POST", "/v1/admin/events/\(id)/check-in", ["user_id": person, "attended": came]) }
    /// `to` is booked, waiting or everyone. Gives how many people it went to.
    public func message(_ id: Int64, _ text: String, to: String) async throws -> Int {
        guard !text.trimmed.isEmpty else { throw ConnectionProblem("Write the message first.") }
        return Doc.count(try await change("POST", "/v1/admin/events/\(id)/message", ["text": text.trimmed, "to": to])["recipients"])
    }

    public func traders() async throws -> [Trader] { Doc.docs(try await read("/v1/admin/traders")["traders"]).map(Trader.init) }
    public func saveTrader(_ t: Trader) async throws { try await change("PATCH", "/v1/admin/traders/\(t.id)", t.patch) }
    public func setPicture(_ id: Int64, _ image: TraderAvatar) async throws { try await upload("/v1/admin/traders/\(id)/avatar", image.bytes, image.mime) }
    public func removePicture(_ id: Int64) async throws { try await change("DELETE", "/v1/admin/traders/\(id)/avatar") }

    public func courses() async throws -> [AdminCourse] {
        Doc.docs(try await read("/v1/admin/training/courses")["tracks"]).filter { Doc.isTrue($0["custom"]) }.map {
            AdminCourse(id: Doc.str($0["id"]), title: Doc.str($0["title"]), lessons: Doc.docs($0["lessons"]).count, published: !Doc.isFalse($0["published"]))
        }
    }
    public func saveCourse(_ form: CourseForm) async throws { try await change("PUT", "/v1/admin/training/courses", try form.body()) }
    public func removeCourse(_ id: String) async throws { try await change("DELETE", "/v1/admin/training/courses/\(Self.part(id))") }
    public func holds() async throws -> TrainingHolds {
        let d = try await read("/v1/admin/training/risk-reviews")
        return TrainingHolds(cleared: Doc.count(d["cleared_learners"]), held: Doc.count(d["hold_learners"]), holds: Doc.docs(d["holds"]).map {
            TrainingHolds.Hold(id: Doc.ms($0["user_id"]), name: Doc.str($0["name"]), email: Doc.str($0["email"]), reasons: Doc.words($0["reasons"]))
        })
    }
    public func clearHold(_ user: Int64) async throws { try await change("POST", "/v1/admin/training/risk-reviews/\(user)/clear") }
}

// MARK: - the brand

public struct BotGroup: Equatable, Identifiable {
    public var id = UUID()
    public var chat = "", title = "", invite = ""
    public init() {}
    init(_ d: JSONDoc) { chat = RawJSON.text(d["chat_id"]) ?? (d["chat_id"] as? NSNumber)?.stringValue ?? ""; title = Doc.str(d["title"]); invite = Doc.str(d["invite_link"]) }
}
public struct BotSettings: Equatable {
    public enum Token: String, CaseIterable, Equatable {
        case keep = "preserve", change, clear
        public var label: String { self == .keep ? "Keep the token" : self == .change ? "Change it" : "Remove the bot" }
    }
    public var username, version: String
    public var groups: [BotGroup]
}

public struct AuditLine: Equatable, Identifiable {
    public var id, atMs: Int64
    public var actor: Int64?
    public var action, target, brand: String
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); atMs = Doc.ms(d["at_ms"]); actor = Doc.maybe(d["actor"]).map { Int64($0) }; action = Doc.str(d["action"]); target = Doc.str(d["target"]); brand = Doc.str(d["tenant_id"])
    }
    public var title: String { HubWords.sentence(action.replacingOccurrences(of: "_", with: " ").replacingOccurrences(of: ".", with: " ")) }
    public var who: String { actor.map { "User \($0)" } ?? "The system" }
}

extension AdminDesk {
    /// `on` is the brand's switches, which only its owner may change; nil leaves them.
    public func saveBrand(name: String, accent: String, registration: String, on: Set<String>?) async throws {
        guard !name.trimmed.isEmpty else { throw ConnectionProblem("The brand needs a name.") }
        guard accent.isEmpty || AdminBrand.colour(accent) else { throw ConnectionProblem("The colour is written like #d9a441.") }
        var body: JSONDoc = ["name": name.trimmed, "registration": registration]
        if !accent.isEmpty { body["accent"] = accent }
        if let on { body["switches"] = Dictionary(uniqueKeysWithValues: AdminBrand.switches.map { ($0.key, on.contains($0.key)) }) }
        try await change("PATCH", "/v1/admin/branding", body)
    }
    public func setLogo(_ bytes: Data) async throws {
        guard bytes.count <= 256 * 1024 else { throw ConnectionProblem("The logo is over 256 KB. Save it smaller and try again.") }
        try await upload("/v1/admin/branding/logo", bytes, try TraderAvatar(bytes: bytes).mime)
    }
    public func bot() async throws -> BotSettings {
        let d = try await read("/v1/admin/telegram")
        return BotSettings(username: Doc.str(d["username"]), version: RawJSON.text(d["version"]) ?? (d["version"] as? NSNumber)?.stringValue ?? "", groups: Doc.docs(d["groups"]).map(BotGroup.init))
    }
    public func saveBot(_ groups: [BotGroup], token: BotSettings.Token, secret: String, version: String) async throws {
        guard let read = Int64(version), read >= 0 else { throw ConnectionProblem("Read the bot\u{2019}s settings again first.") }
        let list: [JSONDoc] = token == .clear ? [] : groups.map { ["chat_id": $0.chat.trimmed, "title": $0.title.trimmed, "invite_link": $0.invite.trimmed] }
        let text = String(decoding: try RawJSON.data(list), as: UTF8.self)
        let body = try HubTelegramConfiguration.request(tokenAction: token.rawValue, token: token == .change ? secret : "", groups: text)
        let reply = try await hub.authed("PUT", "/v1/admin/telegram?expected_version=\(version)", body: body, refreshOn401: false, acting: tenant)
        _ = try HubTelegramConfiguration.response(reply, after: version)
    }
    public func audit(platform: Bool, before: Int64?) async throws -> [AuditLine] {
        Doc.docs(try await read((platform ? "/v1/platform/audit" : "/v1/admin/audit") + "?limit=100" + (before.map { "&before=\($0)" } ?? ""))["audit"]).map(AuditLine.init)
    }
}

// MARK: - the platform

public struct BrandDomains: Equatable {
    public struct Domain: Equatable, Identifiable { public var id: String, verified: Bool }
    public var target: String
    public var fixed: [String]
    public var domains: [Domain]
}

public struct PlatformChannel: Equatable, Identifiable {
    public var id: Int64
    public var name, symbol, topic: String
    public var on: Bool
    public var parent, topicId: Int64?
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); name = Doc.str(d["name"]); symbol = Doc.str(d["default_symbol"]); on = Doc.isTrue(d["enabled"]); topic = Doc.str(d["topic"])
        parent = Doc.maybe(d["parent_id"]).map { Int64($0) }; topicId = Doc.maybe(d["topic_id"]).map { Int64($0) }
    }
    private static func group(_ name: String) -> String { name.hasPrefix("General \u{2014} ") ? String(name.dropFirst("General \u{2014} ".count)) : name }

    /// Each forum group with its topics under it, everything else by name.
    public static func listed(_ rows: [PlatformChannel]) -> [PlatformChannel] {
        let byId = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        func home(_ c: PlatformChannel) -> Int64 { if let p = c.parent, c.topicId != nil, byId[p] != nil { return p }; return c.id }
        func key(_ c: PlatformChannel) -> (String, Int64, Int, String, Int64) {
            let h = home(c)
            return (group(byId[h]?.name ?? "").lowercased(), h, h == c.id ? 0 : 1, c.name.lowercased(), c.id)
        }
        return rows.map { ($0, key($0)) }.sorted { $0.1 < $1.1 }.map(\.0)
    }
    public func place(_ rows: [PlatformChannel]) -> String {
        guard let parent, topicId != nil else { return "" }
        return rows.first { $0.id == parent }.map { "Topic in \(Self.group($0.name))" } ?? "Forum topic"
    }
}

/// Pounds and pence, as partners are billed.
public enum Pence {
    public static func words(_ pence: Int64) -> String { "\(pence < 0 ? "\u{2212}" : "")\u{00A3}\(Format.number(abs(Double(pence)) / 100))" }
    public static func read(_ text: String) -> Int64? {
        guard text.trimmed.range(of: "^\\d{1,9}(\\.\\d{1,2})?$", options: .regularExpression) != nil, let value = Double(text.trimmed) else { return nil }
        return Int64((value * 100).rounded())
    }
}

public struct PartnerApplication: Equatable, Identifiable {
    public var id: Int64
    public var brand, contact, email, website, message, introducedBy, status, tenant, address, plan: String
    public var atMs: Int64
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); brand = Doc.str(d["brand"]); contact = Doc.str(d["contact"]); email = Doc.str(d["email"]); website = Doc.str(d["website"]); message = Doc.str(d["message"])
        introducedBy = Doc.str(d["introduced_by"]); status = Doc.str(d["status"]); tenant = Doc.str(d["tenant_id"]); address = Doc.str(d["address"])
        atMs = Doc.has(d, "decided_ms") ? Doc.ms(d["decided_ms"]) : Doc.ms(d["created_ms"])
        let terms = Doc.obj(d["terms"]), p = Doc.obj(terms["plan"]), monthly = Doc.ms(p["monthly"]), setup = Doc.ms(p["setup"])
        let price = Doc.str(d["billing"]) == "annual" ? "\(Pence.words(monthly * Doc.ms(terms["annual_months"]))) a year" : "\(Pence.words(monthly)) a month"
        plan = "\(Doc.str(p["name"])): \(price)\(setup > 0 ? " and \(Pence.words(setup)) to set up" : ""). \(Doc.count(p["members"])) members, then \(Pence.words(Doc.ms(p["extra_member"]))) each a month."
    }
    public static func statusWords(_ s: String) -> String { ["waiting": "\u{25CB} Waiting for you", "approved": "\u{2713} Approved", "rejected": "\u{2715} Turned down", "closed": "\u{2715} Closed"][s] ?? s }
}
public struct PartnerPerson: Equatable, Identifiable {
    public var id: Int64
    public var code, name, email, website, status: String
    public var upline: Int64?
    public var earned, owed: Int64
    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); code = Doc.str(d["code"]); name = Doc.str(d["name"]); email = Doc.str(d["email"]); website = Doc.str(d["website"]); status = Doc.str(d["status"])
        upline = Doc.maybe(d["upline"]).map { Int64($0) }; earned = Doc.ms(d["earned"]); owed = Doc.ms(d["owed"])
    }
    public var title: String { name.isEmpty ? "Partner \(code)" : name }
}
public struct PartnerPayment: Equatable, Identifiable {
    public var id, application, amount, paidMs: Int64
    public var reference: String
    public var refunded: Bool
    init(_ d: JSONDoc) { id = Doc.ms(d["id"]); application = Doc.ms(d["application"]); amount = Doc.ms(d["amount"]); paidMs = Doc.ms(d["paid_ms"]); reference = Doc.str(d["reference"]); refunded = Doc.has(d, "refunded_ms") }
}
public struct PartnerBook: Equatable {
    public var applications: [PartnerApplication]
    public var partners: [PartnerPerson]
    public var payments: [PartnerPayment]
}

extension AdminDesk {
    public func brands() async throws -> [AdminBrand] {
        Doc.docs(try await read("/v1/platform/tenants")["tenants"]).map { AdminBrand(Doc.obj($0["tenant"]), channels: Doc.docs($0["channels"]).map { Doc.str($0["name"]) }) }
    }
    public func addBrand(id: String, name: String, accent: String) async throws {
        guard AdminBrand.idValid(id) else { throw ConnectionProblem("The brand ID is 2 to 40 small letters and digits.") }
        guard AdminBrand.colour(accent) else { throw ConnectionProblem("The colour is written like #d9a441.") }
        try await change("POST", "/v1/platform/tenants", ["id": id, "name": name.trimmed, "accent": accent])
    }
    public func setBrand(_ id: String, active: Bool) async throws { try await change("PATCH", "/v1/platform/tenants/\(Self.part(id))", ["status": active ? "active" : "suspended"]) }
    public func addOwner(_ brand: String, name: String, email: String) async throws -> String? {
        RawJSON.text(try await change("POST", "/v1/platform/tenants/\(Self.part(brand))/users", ["name": name.trimmed, "email": email.trimmed, "role": "owner"])["temporary_password"])
    }
    public func domains(_ brand: String) async throws -> BrandDomains {
        let d = try await read("/v1/platform/tenants/\(Self.part(brand))/domains")
        return BrandDomains(target: Doc.str(d["cname_target"]), fixed: Doc.words(d["config_domains"]), domains: Doc.docs(d["domains"]).map { BrandDomains.Domain(id: Doc.str($0["host"]), verified: Doc.has($0, "verified_ms")) })
    }
    public func addDomain(_ brand: String, _ host: String) async throws { try await change("POST", "/v1/platform/tenants/\(Self.part(brand))/domains", ["host": host.trimmed.lowercased()]) }
    /// What the check found, in words.
    public func checkDomain(_ brand: String, _ host: String) async throws -> String {
        let d = try await change("POST", "/v1/platform/tenants/\(Self.part(brand))/domains/\(Self.part(host))/verify")
        if Doc.isTrue(d["ok"]) { return "\u{2713} \(host) is working." }
        let why = Doc.str(d["error"])
        return "\u{25B3} " + (why.isEmpty ? "\(host) does not point here yet." : HubWords.sentence(why))
    }
    public func removeDomain(_ brand: String, _ host: String) async throws { try await change("DELETE", "/v1/platform/tenants/\(Self.part(brand))/domains/\(Self.part(host))") }

    public func channels() async throws -> [PlatformChannel] { PlatformChannel.listed(Doc.docs(try await read("/v1/platform/channels")["channels"]).map(PlatformChannel.init)) }
    public func setChannel(_ id: Int64, on: Bool) async throws { try await change("PUT", "/v1/platform/channels/\(id)", ["enabled": on]) }
    public func changeChannel(_ id: Int64, name: String, symbol: String) async throws { try await change("PUT", "/v1/platform/channels/\(id)", ["name": name.trimmed, "default_symbol": symbol.trimmed]) }
    public func removeChannel(_ id: Int64) async throws { try await change("DELETE", "/v1/platform/channels/\(id)") }
    public func offer(_ channel: Int64, to brand: String, label: String) async throws { try await change("PUT", "/v1/platform/tenants/\(Self.part(brand))/channels/\(channel)", ["access": "grant", "label": label.trimmed]) }
    public func withdraw(_ channel: Int64, from brand: String) async throws { try await change("DELETE", "/v1/platform/tenants/\(Self.part(brand))/channels/\(channel)") }
    /// The desk's own settings or channels file, as it was exported.
    public func importChannels(_ file: Data) async throws -> Int {
        guard file.count <= 1_048_576, (try? JSONSerialization.jsonObject(with: file)) != nil else { throw ConnectionProblem("This is not a channels file exported by the desk.") }
        let reply = try await hub.authed("POST", "/v1/platform/channels/import", body: file, refreshOn401: false)
        return Doc.count(try RawJSON.object(reply)["imported"])
    }

    public func partners() async throws -> PartnerBook {
        let apps = try await read("/v1/platform/partners"), people = try await read("/v1/platform/affiliates")
        return PartnerBook(applications: Doc.docs(apps["applications"]).map(PartnerApplication.init), partners: Doc.docs(people["partners"]).map(PartnerPerson.init), payments: Doc.docs(people["payments"]).map(PartnerPayment.init))
    }
    public func approve(_ a: PartnerApplication, brand: String) async throws {
        guard AdminBrand.idValid(brand) else { throw ConnectionProblem("The brand ID is 2 to 40 small letters and digits.") }
        try await change("POST", "/v1/platform/partners/\(a.id)/approve", ["tenant": brand])
    }
    public func turnDown(_ a: PartnerApplication) async throws { try await change("POST", "/v1/platform/partners/\(a.id)/reject") }
    public func setAddress(_ a: PartnerApplication, _ host: String) async throws {
        try await change("PUT", "/v1/platform/partners/\(a.id)/address", ["address": Doc.orNull(host.trimmed.isEmpty ? nil : host.trimmed)])
    }
    public func recordPayment(_ a: PartnerApplication, reference: String, pence: Int64, paid: Date) async throws {
        guard !reference.trimmed.isEmpty, pence > 0 else { throw ConnectionProblem("Give the reference and an amount above zero.") }
        try await change("POST", "/v1/platform/partners/\(a.id)/payments", ["reference": reference.trimmed, "amount": pence, "paid_ms": DayWords.ms(paid)])
    }
    public func refund(_ p: PartnerPayment) async throws { try await change("POST", "/v1/platform/payments/\(p.id)/refund") }
    /// approved, rejected or closed.
    public func decide(_ p: PartnerPerson, _ status: String) async throws { try await change("POST", "/v1/platform/affiliates/\(p.id)/decide", ["status": status]) }
    public func markPaid(_ p: PartnerPerson) async throws { try await change("POST", "/v1/platform/affiliates/\(p.id)/paid", ["amount": p.owed]) }
}
