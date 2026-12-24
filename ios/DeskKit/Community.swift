import Foundation

// Live calls, hubs and events, and the traders (`/v1/live-calls`, `/v1/events`,
// `/v1/hubs`, `/v1/traders`; web/src/api/community.ts, web/src/community).

/// A date from the server, in the clock of this device.
public enum DayWords {
    private static func make(_ pattern: String, _ zone: TimeZone) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_GB")
        f.timeZone = zone
        f.dateFormat = pattern
        return f
    }
    public static func date(_ ms: Int64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1000) }
    public static func ms(_ date: Date) -> Int64 { Int64((date.timeIntervalSince1970 * 1000).rounded()) }
    /// "Thu 24 Dec, 18:00"
    public static func when(_ ms: Int64, zone: TimeZone = .current) -> String { make("EEE d MMM, HH:mm", zone).string(from: date(ms)) }
    public static func time(_ ms: Int64, zone: TimeZone = .current) -> String { make("HH:mm", zone).string(from: date(ms)) }
    /// "Thursday 24 December"
    public static func day(_ d: Date, zone: TimeZone = .current) -> String { make("EEEE d MMMM", zone).string(from: d) }
    public static func shortDay(_ d: Date, zone: TimeZone = .current) -> String { make("d MMM", zone).string(from: d) }
    public static func month(_ d: Date, zone: TimeZone = .current) -> String { make("MMMM yyyy", zone).string(from: d) }
}

extension Doc {
    static func ms(_ value: Any?) -> Int64 { Int64(exactly: num(value).rounded()) ?? 0 }
    static func orNull(_ value: Any?) -> Any { value ?? NSNull() }
    static func count(_ value: Any?) -> Int { Int(exactly: num(value).rounded()) ?? 0 }
    /// Nil when it is missing, which is not the same as none.
    static func maybe(_ value: Any?) -> Int? { RawJSON.number(value).flatMap { Int(exactly: $0.rounded()) } }
}

// MARK: - live calls

public struct LiveCall: Equatable, Identifiable {
    public var id: Int64
    public var title, about, status: String
    public var educatorId: Int64?
    public var educator: String
    public var startsMs: Int64
    public var minutes: Int
    public var membersOnly, entitled: Bool
    public var joinText, recordingText: String

    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); title = Doc.str(d["title"]); about = Doc.str(d["description"])
        status = Doc.str(d["status"]).isEmpty ? "scheduled" : Doc.str(d["status"])
        let who = Doc.obj(d["educator"])
        educator = Doc.str(who["name"]); educatorId = Doc.maybe(who["id"]).map { Int64($0) }
        startsMs = Doc.ms(d["starts_ms"]); minutes = Doc.count(d["duration_min"])
        membersOnly = Doc.isTrue(d["members_only"]); entitled = Doc.isTrue(d["entitled"])
        joinText = Doc.str(d["join_url"]); recordingText = Doc.str(d["recording_url"])
    }

    public var join: URL? { WebLink.url(joinText) }
    public var recording: URL? { WebLink.url(recordingText) }
    public var line: String { "\(educator.isEmpty ? "" : "With \(educator) \u{00B7} ")\(DayWords.when(startsMs)) \u{00B7} \(minutes) min" }

    public enum Phase: Equatable { case coming, live, ended, cancelled }
    public func phase(_ nowMs: Int64) -> Phase {
        if status == "cancelled" { return .cancelled }
        if startsMs > nowMs { return .coming }
        return nowMs - startsMs < Int64(minutes) * 60_000 ? .live : .ended
    }
    public func words(_ nowMs: Int64) -> String {
        switch phase(nowMs) {
        case .cancelled: return "Cancelled"
        case .live: return "Live now"
        case .ended: return "Ended"
        case .coming:
            let s = (startsMs - nowMs) / 1000
            let days = s / 86_400, hours = (s % 86_400) / 3600
            if days > 0 { return "Starts in \(days) d \(hours) h" }
            return String(format: "Starts in %02d:%02d:%02d", Int(hours), Int((s % 3600) / 60), Int(s % 60))
        }
    }

    public static func list(_ data: Data) throws -> [LiveCall] { Doc.docs(try RawJSON.object(data)["sessions"]).map(LiveCall.init) }
    public static func one(_ data: Data) throws -> LiveCall {
        guard let d = try RawJSON.object(data)["session"] as? JSONDoc else { throw ConnectionProblem("This call could not be read.") }
        return LiveCall(d)
    }
}

// MARK: - hubs and events

public struct MeetPlace: Equatable, Identifiable {
    public var id: Int64
    public var name, city, address, about: String
    public var membersOnly, locked: Bool
    public var upcoming: Int

    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); name = Doc.str(d["name"]); city = Doc.str(d["city"]); address = Doc.str(d["address"]); about = Doc.str(d["description"])
        membersOnly = Doc.isTrue(d["members_only"]); locked = Doc.isTrue(d["locked"]); upcoming = Doc.count(d["upcoming"])
    }
    public static func list(_ data: Data) throws -> [MeetPlace] { Doc.docs(try RawJSON.object(data)["hubs"]).map(MeetPlace.init) }
}

public enum Booking: Equatable { case booked, waiting }

/// What pressing an event's one button does.
public enum BookingAct: Equatable {
    case book, coming, waitlist, cancel, leave
    public var takesPlace: Bool { self == .book || self == .coming || self == .waitlist }
}

public struct BookingStep: Equatable {
    public var act: BookingAct?
    public var label: String
    public var note: String
    public var join: URL?
}

public struct MeetEvent: Equatable, Identifiable {
    public var id: Int64
    public var title, about, location, status: String
    public var online: Bool
    public var place: MeetPlace?
    public var startsMs, endsMs: Int64
    public var capacity, spotsLeft, waitingPosition: Int?
    public var going, waiting: Int
    public var membersOnly, locked, attended, bookingOpen: Bool
    public var booking: Booking?
    public var closesMs: Int64?
    public var joinText, repeats: String

    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); title = Doc.str(d["title"]); about = Doc.str(d["description"]); location = Doc.str(d["location"])
        status = Doc.str(d["status"]).isEmpty ? "scheduled" : Doc.str(d["status"])
        online = Doc.str(d["kind"]) == "online"
        place = (d["hub"] as? JSONDoc).map(MeetPlace.init)
        startsMs = Doc.ms(d["starts_ms"]); endsMs = Doc.ms(d["ends_ms"])
        capacity = Doc.maybe(d["capacity"]); spotsLeft = Doc.maybe(d["spots_left"]); waitingPosition = Doc.maybe(d["waiting_position"])
        going = Doc.count(d["going"]); waiting = Doc.count(d["waiting"])
        membersOnly = Doc.isTrue(d["members_only"]); locked = Doc.isTrue(d["locked"]); attended = Doc.isTrue(d["attended"])
        bookingOpen = !Doc.isFalse(d["booking_open"])
        switch Doc.str(d["my_booking"]) {
        case "booked": booking = .booked
        case "waiting": booking = .waiting
        // An older server says only whether there is a place.
        default: booking = Doc.isTrue(d["rsvp"]) ? .booked : nil
        }
        closesMs = Doc.maybe(d["booking_closes_ms"]).map { Int64($0) }
        joinText = Doc.str(d["join_url"]); repeats = Doc.str(d["repeat_every"])
    }

    public static func list(_ data: Data) throws -> [MeetEvent] { Doc.docs(try RawJSON.object(data)["events"]).map(MeetEvent.init) }
    public static func one(_ data: Data) throws -> MeetEvent {
        guard let d = try RawJSON.object(data)["event"] as? JSONDoc else { throw ConnectionProblem("This event could not be read.") }
        return MeetEvent(d)
    }

    public var cancelled: Bool { status == "cancelled" }
    public func over(_ nowMs: Int64) -> Bool { (endsMs > 0 ? endsMs : startsMs) <= nowMs }

    /// "12 going · 28 places left", "12 going · full", "12 going".
    public var placesWords: String {
        guard let capacity else { return "\(going) going" }
        if let spotsLeft, spotsLeft <= 0 { return "\(going) going \u{00B7} full" }
        let left = spotsLeft ?? capacity
        return "\(going) going \u{00B7} \(left) \(left == 1 ? "place" : "places") left"
    }
    public var whereWords: String {
        if online { return "\u{25C7} Online" }
        let parts = [location, place?.name ?? ""].filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
        return parts.isEmpty ? (locked ? "Place shown to members" : "Place to be confirmed") : parts.joined(separator: ", ")
    }
    public var bookingWords: String {
        switch booking {
        case .booked?: return capacity == nil ? "\u{2713} You are coming" : "\u{2713} You have a place"
        case .waiting?: return "\u{25CB} Waiting list" + (waitingPosition.map { ", number \($0)" } ?? "")
        case nil: return ""
        }
    }
    /// Its own shape for each: a place, waiting, open; a diamond when online.
    public var mark: String { (booking == .booked ? "\u{25CF}" : booking == .waiting ? "\u{25CB}" : "\u{2022}") + (online ? "\u{25C7}" : "") }

    /// A map search for where it is; nil when online or shown to members only.
    public var map: URL? {
        guard !online, !locked else { return nil }
        let address = place?.address.trimmingCharacters(in: .whitespaces) ?? ""
        let text = [address.isEmpty ? location : address, place?.city ?? ""].map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.joined(separator: ", ")
        guard !text.isEmpty else { return nil }
        var c = URLComponents(string: "https://maps.apple.com/")
        c?.queryItems = [URLQueryItem(name: "q", value: text)]
        return c?.url
    }

    /// The one right thing to do about this event now.
    public func step(_ nowMs: Int64) -> BookingStep {
        func none(_ note: String) -> BookingStep { BookingStep(act: nil, label: "", note: note, join: nil) }
        if cancelled { return none("This event was cancelled.") }
        if over(nowMs) { return none("This event has ended.") }
        switch booking {
        case .booked?:
            let link = joinText.hasPrefix("https://") ? WebLink.url(joinText) : nil
            return BookingStep(act: .cancel, label: "Cancel my booking", note: capacity == nil ? "\u{2713} You are coming." : "\u{2713} You have a place.", join: link)
        case .waiting?:
            let note = waitingPosition.map { "You are number \($0) on the waiting list. If a place opens up, it is yours and we will tell you." } ?? "You are on the waiting list."
            return BookingStep(act: .leave, label: "Leave the waiting list", note: note, join: nil)
        case nil: break
        }
        if locked { return none("Members only. Link an MT5 account under the brand to see where it is and to book.") }
        if !bookingOpen { return none("Bookings have closed.") }
        let closes = closesMs.map { "Bookings close \(DayWords.when($0))." } ?? ""
        guard let capacity else { return BookingStep(act: .coming, label: "I\u{2019}m coming", note: closes, join: nil) }
        let left = spotsLeft ?? capacity - going
        if left > 0 { return BookingStep(act: .book, label: "Book a place \u{00B7} \(left) left", note: closes, join: nil) }
        return BookingStep(act: .waitlist, label: "Join the waiting list \u{00B7} position \(waiting + 1)",
                           note: "Every place is taken. If someone cancels, the next person waiting gets their place.", join: nil)
    }

    /// Said after it worked.
    public func doneWords(_ act: BookingAct) -> String {
        switch act {
        case .cancel: return "Your booking is cancelled." + (capacity == nil ? "" : " Your place goes to the next person waiting.")
        case .leave: return "You have left the waiting list."
        case .book, .coming, .waitlist:
            if booking == .waiting { return "You are on the waiting list, number \(waitingPosition ?? waiting)." }
            return act == .coming ? "\u{2713} You are coming. It is in your bookings." : "\u{2713} Your place is booked. It is in your bookings."
        }
    }

    /// A refused booking, in plain words; nil when it is none of these.
    public static func refusal(_ error: Error) -> String? {
        guard let e = error as? HubError else { return nil }
        let m = e.message.lowercased()
        if e.status == 403, m.contains("full") { return "This event is full. Every place has been taken." }
        if e.status == 403, m.contains("members only") { return "This event is for members only. Link an MT5 account under the brand to join." }
        if e.status == 400 { return "This event has been cancelled or is over, so places are closed." }
        return nil
    }
}

public struct EventFilter: Equatable {
    public enum Kind: String, CaseIterable, Equatable { case all = "All events", inPerson = "In person", online = "Online" }
    public var kind = Kind.all
    public var mine = false
    public init() {}

    public func keep(_ events: [MeetEvent]) -> [MeetEvent] {
        events.filter { (kind == .all || $0.online == (kind == .online)) && (!mine || $0.booking != nil) }
    }
    public var emptyWords: String {
        if mine { return "You have no bookings in this time. Open an event and book a place, and it shows here." }
        switch kind {
        case .online: return "No online events in this time. New ones appear here as soon as they are set."
        case .inPerson: return "No in-person events in this time. New ones appear here as soon as they are set."
        case .all: return "Nothing is scheduled in this time. New events appear here as soon as they are set."
        }
    }
}

/// The days of a month, a week or the next ninety, Monday first.
public struct EventCalendar {
    public enum View: String, CaseIterable, Equatable { case month = "Month", week = "Week", list = "List" }
    public struct Day: Equatable, Identifiable {
        public var date: Date
        public var inMonth: Bool
        public var events: [MeetEvent]
        public var id: Date { date }
    }

    public static let listDays = 90
    public var calendar: Calendar

    public init(zone: TimeZone = .current) {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = zone
        c.firstWeekday = 2
        calendar = c
    }

    func add(_ days: Int, to date: Date) -> Date { calendar.date(byAdding: .day, value: days, to: date) ?? date }
    public func weekStart(_ date: Date) -> Date {
        let day = calendar.startOfDay(for: date)
        return calendar.startOfDay(for: add(-((calendar.component(.weekday, from: day) + 5) % 7), to: day))
    }
    func monthStart(_ date: Date) -> Date { calendar.date(from: calendar.dateComponents([.year, .month], from: date)) ?? date }

    /// From the first moment shown to just after the last.
    public func range(_ view: View, _ anchor: Date) -> (from: Date, to: Date) {
        switch view {
        case .month:
            let first = monthStart(anchor)
            let last = add(-1, to: calendar.date(byAdding: .month, value: 1, to: first) ?? first)
            return (weekStart(first), add(7, to: weekStart(last)))
        case .week: return (weekStart(anchor), add(7, to: weekStart(anchor)))
        case .list: let from = calendar.startOfDay(for: anchor); return (from, add(Self.listDays, to: from))
        }
    }
    public func moved(_ view: View, _ anchor: Date, by steps: Int) -> Date {
        switch view {
        case .month: return calendar.date(byAdding: .month, value: steps, to: monthStart(anchor)) ?? anchor
        case .week: return add(7 * steps, to: anchor)
        case .list: return add(Self.listDays * steps, to: anchor)
        }
    }
    public func title(_ view: View, _ anchor: Date) -> String {
        if view == .month { return DayWords.month(anchor, zone: calendar.timeZone) }
        let r = range(view, anchor)
        return "\(DayWords.shortDay(r.from, zone: calendar.timeZone)) to \(DayWords.shortDay(add(-1, to: r.to), zone: calendar.timeZone))"
    }

    /// Every day shown, with what is on. An event over several days shows on each of them.
    public func days(_ view: View, _ anchor: Date, _ events: [MeetEvent]) -> [Day] {
        let r = range(view, anchor), month = calendar.component(.month, from: anchor)
        let sorted = events.sorted { $0.startsMs < $1.startsMs }
        var out: [Day] = [], date = r.from
        while date < r.to, out.count < 200 {
            let next = add(1, to: date)
            let from = DayWords.ms(date), to = DayWords.ms(next)
            let on = sorted.filter { e in
                if view == .list { return e.startsMs >= from && e.startsMs < to }
                return e.startsMs < to && (e.startsMs >= from || e.endsMs > from)
            }
            out.append(Day(date: date, inMonth: view != .month || calendar.component(.month, from: date) == month, events: on))
            date = next
        }
        return view == .list ? out.filter { !$0.events.isEmpty } : out
    }
}

/// A private link a calendar app reads: this person's bookings, kept up to date.
public struct CalendarFeed: Equatable {
    public var active: Bool
    public var path: String?
    static func parse(_ data: Data) throws -> CalendarFeed {
        let d = try RawJSON.object(data)
        return CalendarFeed(active: Doc.isTrue(d["active"]), path: Doc.str(d["path"]).isEmpty ? nil : Doc.str(d["path"]))
    }
    /// The link as a calendar app wants it.
    public static func subscribe(_ link: URL) -> URL? {
        var c = URLComponents(url: link, resolvingAgainstBaseURL: false)
        c?.scheme = "webcal"
        return c?.url
    }
}

// MARK: - traders

public struct PathStep: Equatable, Identifiable {
    public static let kinds = [("course", "Course"), ("lesson", "Lesson"), ("link", "Link"), ("note", "Note")]
    public var id = UUID()
    public var kind = "lesson", title = "", url = "", courseId = "", note = ""
    public init() {}
    init(_ d: JSONDoc) {
        let k = Doc.str(d["kind"])
        kind = Self.kinds.contains { $0.0 == k } ? k : "note"
        title = Doc.str(d["title"]); url = Doc.str(d["url"]); courseId = Doc.str(d["course_id"]); note = Doc.str(d["note"])
    }
    public var kindWords: String { Self.kinds.first { $0.0 == kind }?.1 ?? "Note" }
    public var link: URL? { kind == "link" ? WebLink.url(url) : nil }
    var json: JSONDoc { ["kind": kind, "title": title, "url": url, "course_id": courseId, "note": note] }
}

public struct Trader: Equatable, Identifiable {
    public var id: Int64
    public var name, headline, about, notes: String
    public var specialities: [String]
    public var avatar: String?
    public var followers: Int
    public var following, listed: Bool
    public var path: [PathStep]

    init(_ d: JSONDoc) {
        id = Doc.ms(d["id"]); name = Doc.str(d["name"]); headline = Doc.str(d["headline"]); about = Doc.str(d["bio"]); notes = Doc.str(d["learning_notes"])
        specialities = Doc.words(d["specialities"]); avatar = Doc.str(d["avatar_url"]).isEmpty ? nil : Doc.str(d["avatar_url"])
        followers = Doc.count(d["followers"]); following = Doc.isTrue(d["following"]); listed = !Doc.isFalse(d["listed"])
        path = Doc.docs(d["path"]).map(PathStep.init)
    }
    public var followersWords: String { "\(followers) \(followers == 1 ? "follower" : "followers")" }

    public mutating func follow(_ on: Bool) {
        guard on != following else { return }
        following = on
        followers = max(0, followers + (on ? 1 : -1))
    }

    /// What is sent when a profile is saved. A step with neither a title nor a link is left out.
    public var patch: JSONDoc {
        ["headline": headline.trimmingCharacters(in: .whitespacesAndNewlines), "bio": about, "specialities": specialities, "learning_notes": notes,
         "path": path.filter { !$0.title.trimmingCharacters(in: .whitespaces).isEmpty || !$0.url.trimmingCharacters(in: .whitespaces).isEmpty }.map(\.json)] as JSONDoc
    }
    /// "London, A+ , london" becomes London and A+.
    public static func splitList(_ text: String) -> [String] {
        var seen = Set<String>()
        return text.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty && seen.insert($0.lowercased()).inserted }
    }

    public static func list(_ data: Data) throws -> [Trader] { Doc.docs(try RawJSON.object(data)["traders"]).map(Trader.init) }
    static func one(_ data: Data, _ key: String) throws -> Trader {
        guard let d = try RawJSON.object(data)[key] as? JSONDoc else { throw ConnectionProblem("This profile could not be read.") }
        return Trader(d)
    }
}

// MARK: - the hub's calls

extension HubClient {
    public func liveCalls(past: Bool) async throws -> [LiveCall] { try LiveCall.list(try await memberCommunityJSON(kind: "calls", id: nil, past: past)) }
    public func liveCall(_ id: Int64) async throws -> LiveCall { try LiveCall.one(try await memberCommunityJSON(kind: "call", id: id, past: false)) }
    public func liveAlerts() async throws -> Bool { Doc.isTrue(try RawJSON.object(try await memberCommunityJSON(kind: "alerts", id: nil, past: false))["on"]) }
    public func setLiveAlerts(_ on: Bool) async throws -> Bool { Doc.isTrue(try RawJSON.object(try await memberLiveAlertsJSON(on))["on"]) }
    /// How far the server's clock is ahead of this device's, so a countdown runs to the server's time.
    public func liveClockAhead() async throws -> Int64 {
        let d = try RawJSON.object(try await authed("GET", "/v1/live-calls/next"))
        let server = Doc.ms(d["now_ms"])
        return server > 0 ? server - DayWords.ms(Date()) : 0
    }

    public func meetPlaces() async throws -> [MeetPlace] { try MeetPlace.list(try await memberCommunityJSON(kind: "hubs", id: nil, past: false)) }
    public func meetPlace(_ id: Int64) async throws -> (place: MeetPlace, events: [MeetEvent]) {
        let data = try await memberCommunityJSON(kind: "hub", id: id, past: false)
        guard let d = try RawJSON.object(data)["hub"] as? JSONDoc else { throw ConnectionProblem("This hub could not be read.") }
        return (MeetPlace(d), try MeetEvent.list(data))
    }
    public func meetEvents(from: Date, to: Date) async throws -> [MeetEvent] {
        try MeetEvent.list(try await authed("GET", "/v1/events?from_ms=\(DayWords.ms(from))&to_ms=\(DayWords.ms(to))&limit=200"))
    }
    public func meetEvent(_ id: Int64) async throws -> MeetEvent { try MeetEvent.one(try await memberCommunityJSON(kind: "event", id: id, past: false)) }
    public func myBookings() async throws -> [MeetEvent] { try MeetEvent.list(try await memberCommunityJSON(kind: "rsvps", id: nil, past: false)) }
    public func book(_ id: Int64, _ act: BookingAct) async throws -> MeetEvent {
        guard id > 0 else { throw ConnectionProblem("Choose an event.") }
        let path = "/v1/events/\(id)/rsvp" + (act == .waitlist ? "?waitlist=true" : "")
        let data = act.takesPlace ? try await authed("PUT", path, body: Data("{}".utf8), refreshOn401: false) : try await authed("DELETE", path, refreshOn401: false)
        // An older server answers only whether there is a place, so the event is read again.
        if let d = try RawJSON.object(data)["event"] as? JSONDoc { return MeetEvent(d) }
        return try await meetEvent(id)
    }
    /// The event as a file any calendar app opens.
    public func eventFile(_ id: Int64) async throws -> Data { try await authed("GET", "/v1/events/\(id)/ics") }
    public func calendarFeed() async throws -> CalendarFeed { try CalendarFeed.parse(try await authed("GET", "/v1/me/calendar-feed")) }
    /// A new private link; the old one stops working.
    public func newCalendarFeed() async throws -> URL {
        let feed = try CalendarFeed.parse(try await authed("POST", "/v1/me/calendar-feed", body: Data("{}".utf8), refreshOn401: false))
        guard let path = feed.path, path.hasPrefix("/v1/"), let url = URL(string: baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + path) else {
            throw ConnectionProblem("The link was made but could not be read. Make a new one.")
        }
        return url
    }
    public func stopCalendarFeed() async throws { _ = try await authed("DELETE", "/v1/me/calendar-feed", refreshOn401: false) }

    public func traders() async throws -> [Trader] { try Trader.list(try await authed("GET", "/v1/traders")) }
    public func trader(_ id: Int64) async throws -> Trader { try Trader.one(try await authed("GET", "/v1/traders/\(id)"), "trader") }
    public func follow(_ id: Int64, _ on: Bool) async throws {
        _ = try await authed(on ? "PUT" : "DELETE", "/v1/follows/\(id)", body: on ? Data("{}".utf8) : nil)
    }
    public func myTraderProfile() async throws -> Trader { try Trader.one(try await ownTraderProfileJSON(), "profile") }
    public func saveMyTraderProfile(_ t: Trader) async throws -> Trader {
        try Trader.one(try await authed("PATCH", "/v1/me/trader-profile", body: try RawJSON.data(t.patch), refreshOn401: false), "profile")
    }
    public func removeMyPicture() async throws { _ = try await authed("DELETE", "/v1/me/trader-profile/avatar", refreshOn401: false) }
    /// A picture only people signed in may see.
    public func picture(_ path: String) async throws -> Data {
        guard path.hasPrefix("/v1/"), !path.contains("..") else { throw ConnectionProblem("This picture could not be read.") }
        return try await authed("GET", path)
    }
}
