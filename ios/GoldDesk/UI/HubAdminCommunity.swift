import DeskKit
import PhotosUI
import SwiftUI

// Admin: live calls, hubs and events, traders, training.

struct AdminCallsView: View {
    var seat: AdminSeat
    @State private var past = false
    var body: some View {
        AdminPage(title: "Live calls") {
            ChoiceBar(options: [(value: false, label: "Coming up"), (value: true, label: "Past calls")], selection: $past)
            AdminLoad(key: "\(past)") { try await seat.desk.calls(past: past) } content: { list, again in
                Card { AdminRow(title: "Add a live call") { CallEditor(seat: seat, id: nil, form: CallForm(), changed: again) } }
                if list.isEmpty { AdminEmpty(past ? "No past calls." : "No calls are scheduled.") } else {
                    Card { ForEach(list) { c in
                        AdminRow(title: c.title, line: "\(c.line)\(c.status == "cancelled" ? " \u{00B7} \u{2715} Cancelled" : "")") { CallEditor(seat: seat, id: c.id, form: CallForm(c), changed: again) }
                    } }
                }
            }
        }
    }
}

private struct CallEditor: View {
    var seat: AdminSeat
    var id: Int64?
    @State var form: CallForm
    var changed: () -> Void
    @State private var people: [Trader] = []
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        AdminPage(title: id == nil ? "Add a live call" : "Edit live call") {
            Card {
                AdminField("Title", $form.title)
                AdminField("About", $form.about, tall: true)
                DatePicker("Starts", selection: $form.starts)
                NumberRow(label: "Minutes", value: form.minutes) { form.minutes = $0 }
                Picker("With", selection: $form.educator) {
                    Text("Nobody named").tag(Int64?.none)
                    ForEach(people) { Text($0.name).tag(Int64?.some($0.id)) }
                    if let e = form.educator, !people.contains(where: { $0.id == e }) { Text("User \(String(e))").tag(Int64?.some(e)) }
                }
                .longPicker().frame(minHeight: Theme.minTap)
                AdminField("Join link", $form.join, keys: .address)
                AdminField("Recording link", $form.recording, keys: .address)
                SwitchRow("Members only", isOn: $form.membersOnly)
                if id != nil { SwitchRow("Cancelled", isOn: $form.cancelled) }
                AdminAct("Save", .main, done: "Saved") { try await seat.desk.saveCall(id, form); changed(); if id == nil { dismiss() } }
            }
            if let id { AdminAct("Delete this call", .danger, ask: "It is gone for good. To keep it on the list, mark it cancelled instead.") { try await seat.desk.removeCall(id); changed(); dismiss() } }
        }
        .task { if seat.can("traders.manage"), let list = try? await seat.desk.traders() { people = list } }
    }
}

struct AdminEventsView: View {
    var seat: AdminSeat
    @State private var past = false
    var body: some View {
        AdminPage(title: "Hubs and events") {
            AdminLoad { try await seat.desk.places() } content: { places, again in
                Card("Hubs") {
                    ForEach(places) { p in AdminRow(title: p.name, line: p.city) { PlaceEditor(seat: seat, id: p.id, form: PlaceForm(p), changed: again) } }
                    AdminRow(title: "Add a hub") { PlaceEditor(seat: seat, id: nil, form: PlaceForm(), changed: again) }
                }
                Heading("Events")
                ChoiceBar(options: [(value: false, label: "Coming up"), (value: true, label: "Past events")], selection: $past)
                AdminLoad(key: "\(past)") { try await seat.desk.events(past: past) } content: { list, reload in
                    Card { AdminRow(title: "Add an event") { EventEditor(seat: seat, id: nil, places: places, form: EventForm(), changed: reload) } }
                    if list.isEmpty { AdminEmpty(past ? "No past events." : "No events are set.") } else {
                        Card { ForEach(list) { e in
                            AdminRow(title: e.event.title, line: "\(DayWords.when(e.event.startsMs))\(e.event.online ? " \u{00B7} online" : "") \u{00B7} \(e.event.going) booked\(e.event.waiting > 0 ? " \u{00B7} \(e.event.waiting) waiting" : "")\(e.event.cancelled ? " \u{00B7} \u{2715} Cancelled" : "")") {
                                EventEditor(seat: seat, id: e.id, places: places, form: EventForm(e.event, cutoffMinutes: e.cutoffMinutes, inSeries: e.inSeries), changed: reload)
                            }
                        } }
                    }
                }
            }
        }
    }
}

private struct PlaceEditor: View {
    var seat: AdminSeat
    var id: Int64?
    @State var form: PlaceForm
    var changed: () -> Void
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        AdminPage(title: id == nil ? "Add a hub" : "Edit hub") {
            Card {
                AdminField("Name", $form.name)
                AdminField("City", $form.city)
                AdminField("Address", $form.address)
                AdminField("About", $form.about, tall: true)
                SwitchRow("Members only", isOn: $form.membersOnly)
                AdminAct("Save", .main, done: "Saved") { try await seat.desk.savePlace(id, form); changed(); if id == nil { dismiss() } }
            }
            if let id { AdminAct("Delete this hub", .danger, ask: "Its events stay, but are no longer tied to it.") { try await seat.desk.removePlace(id); changed(); dismiss() } }
        }
    }
}

private struct EventEditor: View {
    var seat: AdminSeat
    var id: Int64?
    var places: [MeetPlace]
    @State var form: EventForm
    var changed: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        AdminPage(title: id == nil ? "Add an event" : "Edit event") {
            Card {
                AdminField("Title", $form.title)
                AdminField("About", $form.about, tall: true)
                ChoiceBar(options: [(value: false, label: "In person"), (value: true, label: "Online")], selection: $form.online)
                if form.online { AdminField("Join link", $form.join, hint: "Shown only to people with a place.", keys: .address) } else {
                    Picker("Hub", selection: $form.place) {
                        Text("No hub").tag(Int64?.none)
                        ForEach(places) { Text($0.city.isEmpty ? $0.name : "\($0.name), \($0.city)").tag(Int64?.some($0.id)) }
                    }
                    .longPicker().frame(minHeight: Theme.minTap)
                    AdminField("Place", $form.location, hint: "The room, or the address when there is no hub.")
                }
                DatePicker("Starts", selection: Binding(get: { form.starts }, set: { now in form.ends = form.ends.addingTimeInterval(now.timeIntervalSince(form.starts)); form.starts = now }))
                DatePicker("Ends", selection: $form.ends)
                NumberRow(label: "Places, 0 for no limit", value: form.capacity) { form.capacity = $0 }
                Text("With a limit people book a place, and a waiting list opens when it is full. Without one they say they are coming.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                SwitchRow("Close bookings before it starts", isOn: $form.closes)
                if form.closes { NumberRow(label: "Hours before", value: form.closesHours) { form.closesHours = $0 } }
                if id == nil {
                    Text("Repeat").textRole(.titleS)
                    ChoiceList(options: EventForm.Repeat.allCases.map { (value: $0, label: $0.rawValue) }, selection: $form.repeats)
                    if form.repeats != .never {
                        NumberRow(label: "Dates in all, up to \(EventForm.mostDates)", value: form.dates) { form.dates = $0 }
                        Text("Each date is booked on its own. A month without the date is skipped.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                }
                SwitchRow("Members only", isOn: $form.membersOnly)
                if id != nil { SwitchRow("Cancelled", isOn: $form.cancelled) }
                if form.inSeries { SwitchRow("Change the later dates too", note: "Their times stay as they are.", isOn: $form.wholeSeries) }
                AdminAct("Save", .main, done: "Saved") { try await seat.desk.saveEvent(id, form); changed(); if id == nil { dismiss() } }
            }
            if let id {
                AttendeesCard(seat: seat, id: id)
                MessageCard(seat: seat, id: id)
                AdminAct("Delete this event", .danger, ask: "The event and its bookings are gone for good.") { try await seat.desk.removeEvent(id); changed(); dismiss() }
            }
        }
    }
}

private struct AttendeesCard: View {
    var seat: AdminSeat
    var id: Int64
    var body: some View {
        AdminLoad { try await seat.desk.attendees(id) } content: { a, again in
            Card("Who is coming", note: "\(a.booked) booked, \(a.waiting) waiting, \(a.came) came.") {
                if a.people.isEmpty { AdminEmpty("Nobody has booked yet.") }
                ForEach(a.people) { p in
                    VStack(alignment: .leading, spacing: Theme.Space.xs) {
                        KeyValueRow(key: p.name, value: p.words)
                        if !p.waiting { AdminAct(p.came ? "Not here after all" : "Mark as here") { try await seat.desk.checkIn(id, p.id, !p.came); again() } }
                    }
                }
                AdminFile(title: "Get the list as a table", name: "event-\(id)-attendees.csv") { try await seat.desk.attendeesFile(id) }
            }
        }
    }
}

private struct MessageCard: View {
    var seat: AdminSeat
    var id: Int64
    @State private var text = ""
    @State private var to = "booked"
    @State private var sent: Int?
    var body: some View {
        Card("Message them") {
            AdminField("Message", $text, tall: true)
            ChoiceBar(options: [(value: "booked", label: "Booked"), (value: "waiting", label: "Waiting"), (value: "everyone", label: "Everyone")], selection: $to)
            AdminAct("Send", .main, ask: "It is sent straight away and cannot be taken back.") { sent = try await seat.desk.message(id, text, to: to); text = "" }
            if let sent { Text("\u{2713} Sent to \(sent) \(sent == 1 ? "person" : "people").").textRole(.titleS) }
        }
    }
}

// MARK: - traders

struct AdminTradersView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "Trader profiles") {
            AdminLoad { try await seat.desk.traders() } content: { list, again in
                if list.isEmpty { AdminEmpty("No traders yet. Open someone under Users and list them as a trader.") } else {
                    Card { ForEach(list) { t in AdminRow(title: t.name, line: t.headline) { AdminTraderEditor(seat: seat, profile: t, changed: again) } } }
                }
            }
        }
    }
}

private struct AdminTraderEditor: View {
    var seat: AdminSeat
    @State var profile: Trader
    var changed: () -> Void
    @State private var chosen: PhotosPickerItem?
    @State private var version = 0

    var body: some View {
        AdminPage(title: profile.name) {
            Card("Picture", note: "PNG, JPEG or WebP, 512 KB or less.") {
                HStack(spacing: Theme.Space.m) {
                    HubPicture(path: profile.avatar, name: profile.name, size: 80, version: version)
                    PhotosPicker(selection: $chosen, matching: .images) { Text("Choose a picture").frame(minHeight: Theme.minTap) }.buttonStyle(.bordered)
                }
                if let chosen {
                    AdminAct("Use this picture", .main, done: "Saved") {
                        guard let bytes = try await chosen.loadTransferable(type: Data.self) else { throw ConnectionProblem("That picture could not be read.") }
                        try await seat.desk.setPicture(profile.id, try TraderAvatar(bytes: bytes))
                        if let now = try await seat.desk.traders().first(where: { $0.id == profile.id }) { profile.avatar = now.avatar }
                        version += 1; self.chosen = nil; changed()
                    }
                }
                if profile.avatar != nil { AdminAct("Remove the picture", .danger, ask: "Members see no picture until another is added.") { try await seat.desk.removePicture(profile.id); profile.avatar = nil; changed() } }
            }
            TraderFields(profile: $profile)
            AdminAct("Save the profile", .main, done: "Saved") { try await seat.desk.saveTrader(profile); changed() }
        }
    }
}

// MARK: - training

struct AdminTrainingView: View {
    var seat: AdminSeat
    @State private var form = CourseForm()

    var body: some View {
        AdminPage(title: "Training and safeguarding") {
            AdminLoad { try await seat.desk.courses() } content: { list, again in
                Card("Your own courses", note: "They show beside the built-in ones.") {
                    if list.isEmpty { AdminEmpty("None yet.") }
                    ForEach(list) { c in
                        KeyValueRow(key: c.title, value: "\(c.published ? "\u{2713} Published" : "\u{25CB} Draft"), \(c.lessons) \(c.lessons == 1 ? "lesson" : "lessons")")
                        AdminAct("Delete \(c.title)", .danger, ask: "Members lose this course.") { try await seat.desk.removeCourse(c.id); again() }
                    }
                }
                Card("Add a course", note: "With one lesson. Using an ID that is already there replaces that course.") {
                    AdminField("ID", $form.id, hint: "Such as london-gold-plan.", keys: .letters)
                    AdminField("Title", $form.title)
                    AdminField("Summary", $form.summary)
                    AdminField("Lesson title", $form.lesson)
                    AdminField("The lesson", $form.text, tall: true)
                    AdminField("Video link, if any", $form.video, keys: .address)
                    SwitchRow("Show it to members now", isOn: $form.published)
                    AdminAct("Save the course", .main, ask: list.contains { $0.id == form.id.lowercased() } ? "This replaces the course with the same ID." : nil, done: "Saved") { try await seat.desk.saveCourse(form); form = CourseForm(); again() }
                }
            }
            if seat.can("users.view") {
                AdminLoad { try await seat.desk.holds() } content: { h, again in
                    Card("On hold", note: "Members whose answers said trading could harm them wait here until someone has talked to them.") {
                        HStack { Metric(label: "Cleared", value: "\(h.cleared)"); Metric(label: "On hold", value: "\(h.held)") }
                        if h.holds.isEmpty { AdminEmpty("Nobody is waiting.") }
                        ForEach(h.holds) { p in
                            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                                Text(p.name.isEmpty ? "User \(String(p.id))" : p.name).textRole(.titleS)
                                Text(p.email).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                                ForEach(p.reasons, id: \.self) { Text("\u{2022} \($0)").textRole(.bodyM) }
                                AdminAct("Let them carry on", ask: "Only when you have talked to them and are sure they are all right.") { try await seat.desk.clearHold(p.id); again() }
                            }
                        }
                    }
                }
            }
        }
    }
}
