import DeskKit
import PhotosUI
import SwiftUI

/// Asks the brand's server, and says what went wrong in the app's voice.
@MainActor
func hubLoad<T>(_ hub: HubModel, _ work: (HubClient) async throws -> T) async -> (T?, String?) {
    guard let client = hub.client else { return (nil, "Not signed in.") }
    do { return (try await work(client), nil) } catch { return (nil, HubWords.problem(error, brand: hub.brandName)) }
}

/// A scrolling page that needs a sign-in, with the way to one when there is none.
struct MemberPage<Content: View>: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    var why: String
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if hub.signedIn { content() } else {
                    Card("Sign in first", note: why) { WideButton("Sign in", .main) { router.open(.profile) } }
                }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hidesKeyboardOnScroll()
        .background(Theme.background)
    }
}

struct MembersOnlyTag: View {
    var body: some View { Label("Members only", systemImage: "lock").textRole(.labelM).foregroundStyle(Theme.textMuted) }
}

/// A row that opens something.
struct OpenRow<Content: View>: View {
    var open: () -> Void
    @ViewBuilder var content: () -> Content
    var body: some View {
        Button(action: open) {
            Card {
                HStack(alignment: .top) {
                    VStack(alignment: .leading, spacing: 2) { content() }
                    Spacer(minLength: Theme.Space.s)
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

// MARK: - live calls

struct LiveCallsView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var past = false
    @State private var calls: [LiveCall]?
    @State private var alerts: Bool?
    @State private var problem: String?
    @State private var opened: Int64?

    var body: some View {
        MemberPage(why: "Live calls are for people signed in to \(hub.brandName).") {
            Text("Live sessions with the traders.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            ChoiceBar(options: [(value: false, label: "Coming up"), (value: true, label: "Past calls")], selection: $past)
            if let alerts { LiveAlertSwitch(on: alerts) { self.alerts = $0 } }
            if let problem { ProblemLine(problem) }
            if let calls {
                if calls.isEmpty {
                    EmptyCard(title: past ? "No past calls" : "No call is scheduled yet",
                              message: past ? "Recordings appear here after each call." : "The next one appears here as soon as it is set.")
                }
                ForEach(calls) { c in
                    OpenRow { opened = c.id } content: {
                        Text(c.title).textRole(.titleM).foregroundStyle(Theme.text)
                        Text(c.line).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        Text(c.words(DayWords.ms(Date()))).textRole(.labelL).foregroundStyle(Theme.text)
                        if c.membersOnly { MembersOnlyTag() }
                    }
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .refreshable { await load() }
        .task(id: "\(hub.signedIn)|\(past)") { await load() }
        .navigationDestination(item: $opened) { id in LiveCallPage(id: id, alerts: $alerts).smallTitle() }
    }

    private func load() async {
        guard hub.signedIn else { return }
        let wanted = past
        let (list, why) = await hubLoad(hub) { try await $0.liveCalls(past: wanted) }
        guard wanted == past else { return }
        if let list { calls = list } else if !Task.isCancelled { calls = nil }
        problem = Task.isCancelled ? nil : why
        if alerts == nil { alerts = await hubLoad(hub) { try await $0.liveAlerts() }.0 }
    }
}

private struct LiveAlertSwitch: View {
    @EnvironmentObject private var hub: HubModel
    var on: Bool
    var changed: (Bool) -> Void
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            SwitchRow("Remind me", note: "A day and 15 minutes before each call you can join.", isOn: Binding(get: { on }, set: { set($0) })).disabled(busy)
            if let problem { ProblemLine(problem) }
        }
    }
    private func set(_ next: Bool) {
        busy = true
        Task {
            let (now, why) = await hubLoad(hub) { try await $0.setLiveAlerts(next) }
            busy = false
            problem = why
            if let now { changed(now) }
        }
    }
}

private struct LiveCallPage: View {
    @EnvironmentObject private var hub: HubModel
    var id: Int64
    @Binding var alerts: Bool?
    @State private var call: LiveCall?
    @State private var ahead: Int64 = 0
    @State private var problem: String?
    @Environment(\.openURL) private var openURL

    var body: some View {
        MemberPage(why: "Live calls are for people signed in to \(hub.brandName).") {
            if let problem { ProblemLine(problem) }
            if let c = call {
                TimelineView(.periodic(from: .now, by: 1)) { tick in
                    let now = DayWords.ms(tick.date) + ahead, phase = c.phase(now)
                    Card(c.title, note: c.line) {
                        Text(c.words(now)).textRole(.headlineS).figures()
                        if c.membersOnly { MembersOnlyTag() }
                        if !c.about.isEmpty { Text(c.about).textRole(.bodyL).fixedSize(horizontal: false, vertical: true) }
                        if c.entitled {
                            if let url = c.join, phase == .coming || phase == .live { WideButton("Join the call", .main) { openURL(url) } }
                            if let url = c.recording { WideButton("Watch the recording") { openURL(url) } }
                            if c.join == nil, phase == .coming || phase == .live {
                                Text("The join link appears here before the call starts.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                            }
                        } else {
                            Text("This call is for members. Link an MT5 account under the brand to get its join link and recording.").textRole(.bodyM)
                        }
                    }
                }
                if let on = alerts { LiveAlertSwitch(on: on) { alerts = $0 } }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .navigationTitle("Live call")
        .refreshable { await load() }
        .task { await load() }
    }

    private func load() async {
        let (c, why) = await hubLoad(hub) { try await $0.liveCall(id) }
        if let c { call = c }
        problem = why
        // The countdown runs to the server's clock when it can be read.
        if let gap = await hubLoad(hub, { try await $0.liveClockAhead() }).0 { ahead = gap }
    }
}

// MARK: - hubs and events

struct EventsView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var view = EventCalendar.View.month
    @State private var anchor = Date()
    @State private var picked: Date?
    @State private var filter = EventFilter()
    @State private var events: [MeetEvent]?
    @State private var places: [MeetPlace] = []
    @State private var problem: String?
    @State private var opened: Open?

    enum Open: Hashable { case event(Int64), place(Int64), bookings }
    private var calendar: EventCalendar { EventCalendar() }

    var body: some View {
        MemberPage(why: "Hubs and events are for people signed in to \(hub.brandName).") {
            WideButton("My bookings") { opened = .bookings }
            ChoiceBar(options: EventCalendar.View.allCases.map { (value: $0, label: $0.rawValue) }, selection: $view)
            Chips(options: EventFilter.Kind.allCases.map { (value: $0, label: $0.rawValue) }, picked: { $0 == filter.kind }) { filter.kind = $0 }
            SwitchRow("Only my bookings", isOn: $filter.mine)
            period
            if let problem { ProblemLine(problem) }
            if let events {
                let shown = filter.keep(events)
                if shown.isEmpty { Text(filter.emptyWords).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                let days = calendar.days(view, anchor, shown)
                if view == .month { month(days) } else { ForEach(days) { day($0, empty: "Nothing on.") } }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
            FeedCard()
            Heading("Hubs")
            if places.isEmpty { Text("No hubs yet. Each one appears here with its city and what is on there.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(places) { p in
                OpenRow { opened = .place(p.id) } content: {
                    Text(p.name).textRole(.titleM).foregroundStyle(Theme.text)
                    Text([p.city, p.upcoming > 0 ? "\(p.upcoming) coming up" : "nothing scheduled"].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    if p.membersOnly { MembersOnlyTag() }
                }
            }
        }
        .refreshable { await load() }
        .task(id: "\(hub.signedIn)|\(view.rawValue)|\(calendar.range(view, anchor).from.timeIntervalSince1970)") { await load() }
        .navigationDestination(item: $opened) { open in
            Group {
                switch open {
                case let .event(id): EventPage(id: id) { changed($0) }
                case let .place(id): PlacePage(id: id)
                case .bookings: BookingsPage()
                }
            }
            .smallTitle()
        }
    }

    private var period: some View {
        VStack(spacing: Theme.Space.s) {
            HStack {
                Button { anchor = calendar.moved(view, anchor, by: -1); picked = nil } label: { Image(systemName: "chevron.left").frame(width: Theme.minTap, height: Theme.minTap) }
                    .accessibilityLabel("Earlier")
                Text(calendar.title(view, anchor)).textRole(.titleM).frame(maxWidth: .infinity)
                Button { anchor = calendar.moved(view, anchor, by: 1); picked = nil } label: { Image(systemName: "chevron.right").frame(width: Theme.minTap, height: Theme.minTap) }
                    .accessibilityLabel("Later")
            }
            .buttonStyle(.borderless)
            HStack {
                Text("\u{25CF} your place  \u{25CB} waiting  \u{2022} open  \u{25C7} online").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                Spacer()
                Button("Today") { anchor = Date(); picked = nil }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
            }
        }
    }

    @ViewBuilder private func month(_ days: [EventCalendar.Day]) -> some View {
        let cal = calendar.calendar
        let chosen = days.first { $0.date == picked } ?? days.first { cal.isDateInToday($0.date) && $0.inMonth } ?? days.first { $0.inMonth }
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 2), count: 7), spacing: 2) {
            ForEach(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"], id: \.self) { Text($0).textRole(.labelM).foregroundStyle(Theme.textMuted) }
            ForEach(days) { d in
                let on = d.date == chosen?.date
                Button { picked = d.date } label: {
                    VStack(spacing: 2) {
                        Text("\(cal.component(.day, from: d.date))").textRole(.bodyM).underline(cal.isDateInToday(d.date))
                        Text(d.events.prefix(3).map(\.mark).joined() + (d.events.count > 3 ? "+" : "")).font(.caption2).lineLimit(1).minimumScaleFactor(0.6)
                    }
                    .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    .foregroundStyle(d.inMonth ? Theme.text : Theme.textMuted)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(on ? Theme.surfaceRaised : Color.clear))
                    .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(on ? Theme.accent : Color.clear))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(DayWords.day(d.date)), \(d.events.isEmpty ? "no events" : d.events.count == 1 ? "1 event" : "\(d.events.count) events")")
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        if let chosen { day(chosen, empty: "Nothing on this day.") }
    }

    private func day(_ d: EventCalendar.Day, empty: String) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Text(DayWords.day(d.date) + (calendar.calendar.isDateInToday(d.date) ? " \u{00B7} Today" : "")).textRole(.titleS)
            if d.events.isEmpty { Text(empty).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            ForEach(d.events) { e in EventRow(event: e) { opened = .event(e.id) } }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func changed(_ e: MeetEvent) {
        if let i = events?.firstIndex(where: { $0.id == e.id }) { events?[i] = e }
    }

    private func load() async {
        guard hub.signedIn else { return }
        let r = calendar.range(view, anchor)
        let (list, why) = await hubLoad(hub) { try await $0.meetEvents(from: r.from, to: r.to) }
        guard !Task.isCancelled else { return }
        events = list
        problem = why
        if let list = await hubLoad(hub, { try await $0.meetPlaces() }).0 { places = list }
    }
}

private struct EventRow: View {
    var event: MeetEvent
    var withDay = false
    var open: () -> Void
    var body: some View {
        OpenRow(open: open) {
            Text("\(event.mark) \(event.title)").textRole(.titleM).foregroundStyle(Theme.text)
            Text("\(withDay ? DayWords.when(event.startsMs) : DayWords.time(event.startsMs)) \u{00B7} \(event.whereWords)\(event.cancelled ? " \u{00B7} Cancelled" : "")").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            Text([event.bookingWords, event.placesWords].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")).textRole(.bodyS).foregroundStyle(Theme.text)
            if event.membersOnly { MembersOnlyTag() }
        }
    }
}

private struct EventPage: View {
    @EnvironmentObject private var hub: HubModel
    var id: Int64
    var changed: (MeetEvent) -> Void = { _ in }
    @State private var event: MeetEvent?
    @State private var problem: String?
    @State private var done: String?
    @State private var busy = false
    @State private var cancelling = false
    @State private var file: URL?
    @Environment(\.openURL) private var openURL

    var body: some View {
        MemberPage(why: "Hubs and events are for people signed in to \(hub.brandName).") {
            if let e = event {
                Card(e.title, note: DayWords.when(e.startsMs) + (e.endsMs > 0 ? " to \(DayWords.when(e.endsMs))" : "")) {
                    booking(e)
                    KeyValueRow(key: "Where", value: e.online ? "Online. The join link shows here once you have a place." : e.whereWords)
                    KeyValueRow(key: "Places", value: e.placesWords + (e.waiting > 0 ? " \u{00B7} \(e.waiting) waiting" : ""))
                    if let p = e.place, !p.city.isEmpty || (!p.address.isEmpty && !e.locked) {
                        KeyValueRow(key: p.name, value: [p.city, e.locked ? "" : p.address].filter { !$0.isEmpty }.joined(separator: ", "))
                    }
                    if !e.repeats.isEmpty { Text("Repeats every \(e.repeats). Each date is booked on its own.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                    if e.membersOnly { MembersOnlyTag() }
                    if !e.about.isEmpty { Text(e.about).textRole(.bodyL).fixedSize(horizontal: false, vertical: true) }
                }
                if !e.cancelled {
                    if let file {
                        ShareLink(item: file) { Label("Open or send the calendar file", systemImage: "calendar.badge.plus").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
                    } else { WideButton("Add to my calendar") { Task { await calendarFile(e) } } }
                }
                if let map = e.map { WideButton("Open in Maps") { openURL(map) } }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
            if let problem { ProblemLine(problem) }
        }
        .navigationTitle("Event")
        .refreshable { await load() }
        .task { await load() }
        .confirmationDialog("Cancel your booking?", isPresented: $cancelling, titleVisibility: .visible) {
            Button("Cancel my booking", role: .destructive) { run(.cancel) }
            Button("Keep my place", role: .cancel) {}
        } message: { Text(event?.capacity == nil ? "You can say you are coming again later." : "Your place goes to the next person waiting.") }
    }

    @ViewBuilder private func booking(_ e: MeetEvent) -> some View {
        let step = e.step(DayWords.ms(Date()))
        if !step.note.isEmpty { Text(step.note).textRole(.bodyM) }
        if let join = step.join { WideButton("Join online", .main) { openURL(join) } }
        if let act = step.act {
            WideButton(busy ? "One moment\u{2026}" : step.label, act.takesPlace ? .main : .danger) {
                if act == .cancel { cancelling = true } else { run(act) }
            }
            .disabled(busy)
        }
        if let done { Text(done).textRole(.titleS) }
    }

    private func load() async {
        let (e, why) = await hubLoad(hub) { try await $0.meetEvent(id) }
        if let e { event = e }
        problem = why
    }

    private func run(_ act: BookingAct) {
        guard !busy, let client = hub.client else { return }
        busy = true; problem = nil; done = nil
        Task {
            defer { busy = false }
            do {
                let next = try await client.book(id, act)
                event = next
                changed(next)
                done = next.doneWords(act)
            } catch {
                problem = MeetEvent.refusal(error) ?? HubWords.problem(error, brand: hub.brandName)
                // The last place may have gone while this was open, so the right button shows again.
                if let now = try? await client.meetEvent(id) { event = now; changed(now) }
            }
        }
    }

    private func calendarFile(_ e: MeetEvent) async {
        let (answer, why) = await hubLoad(hub) { try await $0.eventFile(e.id) }
        problem = why
        guard let data = answer else { return }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("event-\(e.id).ics")
        do { try data.write(to: url, options: .atomic); file = url } catch { problem = "The calendar file could not be saved." }
    }
}

private struct PlacePage: View {
    @EnvironmentObject private var hub: HubModel
    var id: Int64
    @State private var place: MeetPlace?
    @State private var events: [MeetEvent] = []
    @State private var problem: String?
    @State private var opened: Int64?

    var body: some View {
        MemberPage(why: "Hubs and events are for people signed in to \(hub.brandName).") {
            if let problem { ProblemLine(problem) }
            if let p = place {
                Card(p.name, note: [p.city, p.address].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")) {
                    if p.locked { MembersOnlyTag(); Text("The address is shown to members.").textRole(.bodyM) }
                    if !p.about.isEmpty { Text(p.about).textRole(.bodyL).fixedSize(horizontal: false, vertical: true) }
                }
                Heading("Coming up here")
                if events.isEmpty { Text("Nothing is scheduled at this hub yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                ForEach(events) { e in EventRow(event: e, withDay: true) { opened = e.id } }
            }
        }
        .navigationTitle("Hub")
        .navigationDestination(item: $opened) { EventPage(id: $0).smallTitle() }
        .task {
            let (found, why) = await hubLoad(hub) { try await $0.meetPlace(id) }
            if let found { place = found.place; events = found.events }
            problem = why
        }
    }
}

private struct BookingsPage: View {
    @EnvironmentObject private var hub: HubModel
    @State private var events: [MeetEvent]?
    @State private var problem: String?
    @State private var opened: Int64?

    var body: some View {
        MemberPage(why: "Bookings are kept with your sign-in at \(hub.brandName).") {
            if let problem { ProblemLine(problem) }
            if let events {
                if events.isEmpty { EmptyCard(title: "No bookings yet", message: "Open an event and book a place, and it shows here.") }
                ForEach(events) { e in EventRow(event: e, withDay: true) { opened = e.id } }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .navigationTitle("My bookings")
        .navigationDestination(item: $opened) { EventPage(id: $0).smallTitle() }
        .refreshable { await load() }
        // Also after coming back from an event, where a booking may have changed.
        .task(id: opened) { if opened == nil { await load() } }
    }
    private func load() async {
        let (list, why) = await hubLoad(hub) { try await $0.myBookings() }
        if let list { events = list }
        if !Task.isCancelled { problem = why }
    }
}

/// The private link a calendar app reads.
private struct FeedCard: View {
    @EnvironmentObject private var hub: HubModel
    @State private var active = false
    @State private var link: URL?
    @State private var problem: String?
    @State private var busy = false
    @State private var asking = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Card("Put my bookings in my calendar app", note: "A private link your calendar app reads. Your bookings appear there and stay up to date, including changes and cancellations.") {
            if let link {
                if let subscribe = CalendarFeed.subscribe(link) { WideButton("Subscribe on \(DeviceWords.this)", .main) { openURL(subscribe) } }
                ShareLink(item: link) { Label("Send or copy the link", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
                Text("Keep this link to yourself: anyone with it sees your bookings. It is shown only now; make a new one if you lose it.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            } else if active {
                Text("\u{2713} Your calendar link is on. Make a new link to see it again; the old one then stops working.").textRole(.bodyM)
            }
            if let problem { ProblemLine(problem) }
            WideButton(busy ? "One moment\u{2026}" : active ? "Make a new link" : "Make my calendar link") { if active { asking = true } else { make() } }.disabled(busy)
            if active { WideButton("Turn off my calendar link", .danger) { stop() }.disabled(busy) }
        }
        .task { if let feed = await hubLoad(hub, { try await $0.calendarFeed() }).0 { active = feed.active } }
        .confirmationDialog("Make a new link?", isPresented: $asking, titleVisibility: .visible) {
            Button("Make a new link") { make() }
            Button("Keep the old one", role: .cancel) {}
        } message: { Text("Calendars using the old link stop getting your bookings.") }
    }

    private func make() {
        busy = true
        Task {
            let (url, why) = await hubLoad(hub) { try await $0.newCalendarFeed() }
            busy = false; problem = why
            if let url { link = url; active = true }
        }
    }
    private func stop() {
        busy = true
        Task {
            let (_, why) = await hubLoad(hub) { try await $0.stopCalendarFeed() }
            busy = false; problem = why
            if why == nil { link = nil; active = false }
        }
    }
}

// MARK: - traders

/// A picture only people signed in may see.
struct HubPicture: View {
    @EnvironmentObject private var hub: HubModel
    var path: String?
    var name: String
    var size: CGFloat = 56
    /// Changes when the picture behind the same path does.
    var version = 0
    @State private var image: PlatformImage?

    var body: some View {
        Group {
            if let image { Image(platform: image).resizable().scaledToFill() } else {
                Image(systemName: "person.crop.circle").resizable().scaledToFit().foregroundStyle(Theme.textMuted)
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .accessibilityLabel(image == nil ? "No picture" : "\(name)\u{2019}s picture")
        .task(id: "\(path ?? "")|\(version)") {
            guard let path, let data = await hubLoad(hub, { try await $0.picture(path) }).0 else { image = nil; return }
            image = PlatformImage(data: data)
        }
    }
}

struct TradersView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var traders: [Trader]?
    @State private var mine: Trader?
    @State private var problem: String?
    @State private var opened: Open?

    enum Open: Hashable { case trader(Int64), mine }

    var body: some View {
        MemberPage(why: "Meet the traders once you are signed in to \(hub.brandName).") {
            Text("Who they are, what they trade and the path they suggest. Follow one to see the charts they share.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            if mine != nil { WideButton("Edit my trader profile") { opened = .mine } }
            if let problem { ProblemLine(problem) }
            if let traders {
                if traders.isEmpty { EmptyCard(title: "No traders are listed yet", message: "Each one appears here with what they trade and the path they suggest.") }
                ForEach(traders) { t in
                    Card {
                        Button { opened = .trader(t.id) } label: {
                            HStack(alignment: .top, spacing: Theme.Space.m) {
                                HubPicture(path: t.avatar, name: t.name)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(t.name).textRole(.titleM).foregroundStyle(Theme.text)
                                    if !t.headline.isEmpty { Text(t.headline).textRole(.bodyM).foregroundStyle(Theme.text) }
                                    Text((t.specialities + [t.followersWords]).joined(separator: " \u{00B7} ")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                                }
                                Spacer(minLength: 0)
                                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        WideButton(t.following ? "\u{2713} Following" : "Follow", t.following ? .plain : .main) { Task { await follow(t) } }
                    }
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .refreshable { await load() }
        .task(id: "\(hub.signedIn)|\(opened == nil)") { if opened == nil { await load() } }
        .navigationDestination(item: $opened) { open in
            Group {
                switch open {
                case let .trader(id): TraderPage(id: id)
                case .mine: if let mine { TraderEditor(profile: mine) { self.mine = $0 } }
                }
            }
            .smallTitle()
        }
    }

    private func load() async {
        guard hub.signedIn else { return }
        let (list, why) = await hubLoad(hub) { try await $0.traders() }
        guard !Task.isCancelled else { return }
        if let list { traders = list }
        problem = why
        // Only traders have a profile of their own; anyone else is refused, which is not a problem.
        mine = await hubLoad(hub) { try await $0.myTraderProfile() }.0
    }
    private func follow(_ t: Trader) async {
        let (_, why) = await hubLoad(hub) { try await $0.follow(t.id, !t.following) }
        problem = why
        if why == nil, let i = traders?.firstIndex(where: { $0.id == t.id }) { traders?[i].follow(!t.following) }
    }
}

private struct TraderPage: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    var id: Int64
    @State private var trader: Trader?
    @State private var problem: String?
    @Environment(\.openURL) private var openURL

    var body: some View {
        MemberPage(why: "Meet the traders once you are signed in to \(hub.brandName).") {
            if let problem { ProblemLine(problem) }
            if let t = trader {
                Card(t.name, note: t.headline.isEmpty ? nil : t.headline) {
                    HStack(spacing: Theme.Space.m) {
                        HubPicture(path: t.avatar, name: t.name, size: 80)
                        VStack(alignment: .leading, spacing: 2) {
                            if !t.specialities.isEmpty { Text(t.specialities.joined(separator: " \u{00B7} ")).textRole(.bodyM) }
                            Text(t.followersWords).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        }
                    }
                    WideButton(t.following ? "\u{2713} Following" : "Follow", t.following ? .plain : .main) { Task { await follow(t) } }
                    Text(t.about.isEmpty ? "No bio yet." : t.about).textRole(.bodyL).fixedSize(horizontal: false, vertical: true)
                }
                if !t.notes.isEmpty { Card("Learning notes") { Text(t.notes).textRole(.bodyL).fixedSize(horizontal: false, vertical: true) } }
                Card("Learning path") {
                    if t.path.isEmpty { Text("\(t.name) has not set out a path yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    ForEach(Array(t.path.enumerated()), id: \.element.id) { i, step in
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(i + 1). \(step.title.isEmpty ? step.url : step.title)").textRole(.titleS)
                            Text(step.kindWords + (step.note.isEmpty ? "" : ": \(step.note)")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            if let url = step.link { Button("Open the link") { openURL(url) }.buttonStyle(.borderless).frame(minHeight: Theme.minTap) }
                            if step.kind == "course" || step.kind == "lesson" { Button("Open Training") { router.open(.training) }.buttonStyle(.borderless).frame(minHeight: Theme.minTap) }
                        }
                    }
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .navigationTitle("Trader")
        .task {
            let (t, why) = await hubLoad(hub) { try await $0.trader(id) }
            if let t { trader = t }
            problem = why
        }
    }
    private func follow(_ t: Trader) async {
        let (_, why) = await hubLoad(hub) { try await $0.follow(t.id, !t.following) }
        problem = why
        if why == nil { trader?.follow(!t.following) }
    }
}

/// The words and path of a trader's profile; the trader edits their own, staff anyone's.
struct TraderFields: View {
    @Binding var profile: Trader
    @State private var trades = ""

    var body: some View {
        Card("Profile") {
            TextField("Headline, such as Gold scalper, London session", text: $profile.headline).fieldBox()
            TextField("What you trade, with commas between", text: $trades).fieldBox()
                .onChange(of: trades) { _, now in profile.specialities = Array(Trader.splitList(now).prefix(8)) }
            TextField("About", text: $profile.about, axis: .vertical).lineLimit(4...12).padding(.vertical, Theme.Space.s).fieldBox()
            TextField("Learning notes", text: $profile.notes, axis: .vertical).lineLimit(3...12).padding(.vertical, Theme.Space.s).fieldBox()
        }
        .onAppear { trades = profile.specialities.joined(separator: ", ") }
        Card("Learning path, in order", note: "The courses, lessons and links to take, first one first.") {
            ForEach($profile.path) { $step in
                VStack(alignment: .leading, spacing: Theme.Space.s) {
                    HStack {
                        Picker("Kind", selection: $step.kind) { ForEach(PathStep.kinds, id: \.0) { Text($0.1).tag($0.0) } }.pickerStyle(.menu).fixedSize()
                        Spacer()
                        Button { move(step.id, -1) } label: { Image(systemName: "arrow.up").frame(width: Theme.minTap, height: Theme.minTap) }.accessibilityLabel("Move up")
                        Button { move(step.id, 1) } label: { Image(systemName: "arrow.down").frame(width: Theme.minTap, height: Theme.minTap) }.accessibilityLabel("Move down")
                        Button(role: .destructive) { profile.path.removeAll { $0.id == step.id } } label: { Image(systemName: "trash").frame(width: Theme.minTap, height: Theme.minTap) }.accessibilityLabel("Remove this step")
                    }
                    .buttonStyle(.borderless)
                    TextField("Title", text: $step.title).fieldBox()
                    if step.kind == "link" { TextField("https://", text: $step.url).keys(.address).asTyped().autocorrectionDisabled().fieldBox() }
                    TextField("Note", text: $step.note).fieldBox()
                }
                Divider()
            }
            if profile.path.count < 30 { WideButton("Add a step") { profile.path.append(PathStep()) } }
        }
    }
    private func move(_ id: UUID, _ by: Int) {
        guard let i = profile.path.firstIndex(where: { $0.id == id }), profile.path.indices.contains(i + by) else { return }
        profile.path.swapAt(i, i + by)
    }
}

private struct TraderEditor: View {
    @EnvironmentObject private var hub: HubModel
    @State var profile: Trader
    var saved: (Trader) -> Void
    @State private var chosen: PhotosPickerItem?
    @State private var version = 0
    @State private var busy = false
    @State private var problem: String?
    @State private var note: String?

    var body: some View {
        MemberPage(why: "Your profile is kept with your sign-in.") {
            if !profile.listed { ProblemLine("Members do not see your profile yet. It appears once staff list you as a trader.") }
            Card("Picture") {
                HStack(spacing: Theme.Space.m) {
                    HubPicture(path: profile.avatar, name: profile.name, size: 80, version: version)
                    PhotosPicker(selection: $chosen, matching: .images) { Text(profile.avatar == nil ? "Add a picture" : "Change picture").frame(minHeight: Theme.minTap) }.buttonStyle(.bordered)
                    if profile.avatar != nil { Button("Remove", role: .destructive) { Task { await removePicture() } }.buttonStyle(.borderless).frame(minHeight: Theme.minTap) }
                }
                .disabled(busy)
                Text("PNG, JPEG or WebP, 512 KB or less.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            TraderFields(profile: $profile)
            if let problem { ProblemLine(problem) }
            if let note { Text(note).textRole(.titleS) }
            WideButton(busy ? "Saving\u{2026}" : "Save my profile", .main) { Task { await save() } }.disabled(busy)
        }
        .navigationTitle("My trader profile")
        .onChange(of: chosen) { _, item in
            guard let item else { return }
            Task { await upload(item) }
        }
    }

    private func save() async {
        busy = true; note = nil
        let sent = profile
        let (now, why) = await hubLoad(hub) { try await $0.saveMyTraderProfile(sent) }
        busy = false; problem = why
        if let now {
            profile = now; saved(now)
            note = now.listed ? "\u{2713} Saved. Members see the change now." : "\u{2713} Saved. Members see it once staff list you as a trader."
        }
    }
    private func upload(_ item: PhotosPickerItem) async {
        busy = true; note = nil
        defer { busy = false; chosen = nil }
        guard let data = try? await item.loadTransferable(type: Data.self) else { problem = "That picture could not be read."; return }
        let (path, why) = await hubLoad(hub) { client -> String? in
            _ = try await client.uploadTraderAvatarJSON(nil, image: try TraderAvatar(bytes: data))
            return try await client.myTraderProfile().avatar
        }
        problem = why
        if let path { profile.avatar = path; version += 1; saved(profile); note = "\u{2713} Picture saved." }
    }
    private func removePicture() async {
        busy = true; note = nil
        let (_, why) = await hubLoad(hub) { try await $0.removeMyPicture() }
        busy = false; problem = why
        if why == nil { profile.avatar = nil; saved(profile) }
    }
}
