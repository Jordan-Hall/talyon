import DeskKit
import PhotosUI
import SwiftUI

/// One closed trade: its replay, its facts, then the member's own notes on it.
struct HistoryTradePage: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    var row: LedgerRow
    var deals: [CoreDeal]
    var offset: Int64
    var source: String
    var currency: String
    var balanceAfter: Double?
    var login: Int64?
    var channels: [ChannelRef]
    var journal: Bool
    var changed: () -> Void

    @State private var entry: JournalEntry?
    @State private var notes = JournalNotes()
    @State private var typed = TypedTrade(now: Date())
    @State private var playing: Played?
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false
    @State private var deleting = false
    @State private var chosen: PhotosPickerItem?
    @State private var removing: JournalPicture?
    @State private var card: Image?

    private struct Played: Identifiable { let id = 0 }
    private var digits: Int { model.state?.specs[row.trade.symbol]?.digits ?? PriceDigits.of(row.trade.entry) }

    var body: some View {
        let t = row.trade
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(Format.directionTag(t.side)) \(marketName(model.markets.label(t.symbol)))").textRole(.titleM)
                        MoneyText(value: t.net, currency: currency, role: .headlineS)
                        Text([source, HeldWords.between(t.openTime, t.closeTime)].filter { !$0.isEmpty }.joined(separator: ", held ")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    .accessibilityElement(children: .combine)
                    // With no entry price there is nothing to play back.
                    if !deals.isEmpty || (entry ?? row.entry)?.review != nil { WideButton("\u{25B6} Replay this trade", .main) { playing = Played() } }
                    facts
                    Text(whereFrom)
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    if let card {
                        ShareLink(item: card, preview: SharePreview("Trade card", image: card)) { Label("Send or save a picture", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
                    }
                    if let problem { ProblemLine(problem) }
                    if let note { Text(note).textRole(.titleS) }
                    if journal { mine }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle("Closed trade")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .sheetRoom(width: 640, height: 760)
        .fullPage(item: $playing) { _ in TradeReviewView(trade: row.trade, deals: deals, entry: entry ?? row.entry).environmentObject(model) }
        .task {
            card = drawCard()
            guard journal, let id = row.entry?.id else { return }
            await read { try await $0.journalEntry(id) }
        }
        .onChange(of: chosen) { _, item in if let item { Task { await add(item) } } }
        .confirmationDialog("Delete this trade?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete this trade", role: .destructive) { Task { await delete() } }
            Button("Keep it", role: .cancel) {}
        } message: { Text("It leaves your journal and its screenshots go with it. This cannot be undone.") }
        .confirmationDialog("Remove this screenshot?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { picture in
            Button("Remove", role: .destructive) { Task { await remove(picture) } }
            Button("Keep it", role: .cancel) {}
        }
    }

    private var whereFrom: String {
        if row.kind == .logged { return "Logged by hand. MT5 does not have this trade, so you can change or delete it." }
        if row.kind == .account && model.onPaper { return "From your paper account. These cannot be changed." }
        guard let number = row.account ?? login else { return "From an MT5 account. These cannot be changed." }
        return "From MT5 account \(number). These cannot be changed."
    }

    private var facts: some View {
        let all = TradeLedger.facts(row, digits: digits, offsetSeconds: offset, balanceAfter: balanceAfter, deals: deals.count)
        return LazyVGrid(columns: [GridItem(.flexible(), alignment: .topLeading), GridItem(.flexible(), alignment: .topLeading)], alignment: .leading, spacing: Theme.Space.m) {
            ForEach(all, id: \.label) { f in
                VStack(alignment: .leading, spacing: 0) {
                    Text(f.label).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    Text(f.value).textRole(.bodyM).figures().fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
        }
    }

    @ViewBuilder private var mine: some View {
        if let entry {
            if entry.manual { Card("The trade") { TypedTradeFields(trade: $typed) } }
            Card("Your notes") { JournalNotesFields(notes: $notes) }
            Card("Screenshots", note: "Up to 6. Each is made small enough to send.") {
                ForEach(entry.pictures) { p in
                    JournalPictureView(id: p.id, owner: nil)
                    Button("Remove this screenshot", role: .destructive) { removing = p }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
                }
                if entry.pictures.count < 6 { PhotosPicker(selection: $chosen, matching: .images) { Text("Add a screenshot").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered) }
            }
            .disabled(busy)
            WideButton(busy ? "Saving\u{2026}" : "Save", .main) { Task { await save(entry) } }.disabled(busy)
            if entry.manual { WideButton("Delete this trade\u{2026}", .danger) { deleting = true }.disabled(busy) }
        } else if row.entry != nil {
            if problem == nil { ProgressView("Reading your notes\u{2026}") }
            else { WideButton("Try again") { Task { if let id = row.entry?.id { await read { try await $0.journalEntry(id) } } } } }
        } else {
            // Writing a note is what puts this trade in the journal, so it is said first.
            Card("Your notes", note: "Your journal does not have this trade yet. Adding a note sends this one trade to your journal on \(hub.brandName).") {
                WideButton(busy ? "Adding\u{2026}" : "Add a note") { Task { await begin() } }.disabled(busy)
            }
        }
    }

    private func take(_ e: JournalEntry) { entry = e; notes = JournalNotes(e); typed = TypedTrade(e, now: Date()) }

    private func read(_ work: (HubClient) async throws -> JournalEntry) async {
        let (found, why) = await hubLoad(hub, work)
        problem = why
        if let found { take(found) }
    }
    private func begin() async {
        guard let login, row.kind == .account else { return }
        busy = true
        let (found, why) = await hubLoad(hub) { try await $0.journalEntry(for: row.trade, deals: deals, login: login, channels: channels) }
        busy = false
        if let made = found ?? nil { take(made); problem = nil; changed() } else { problem = why ?? "Your journal does not have this trade yet. Try again in a moment." }
    }
    private func save(_ e: JournalEntry) async {
        var fields: [String: Any]?
        if e.manual {
            switch typed.fields() {
            case let .success(f): fields = f
            case let .failure(why): problem = why.message; note = nil; return
            }
        }
        busy = true; note = nil
        let (now, why) = await hubLoad(hub) { try await $0.saveJournal(e, notes, fields: fields) }
        busy = false; problem = why
        if let now { take(now); note = "\u{2713} Saved."; changed() }
    }
    private func delete() async {
        guard let id = entry?.id else { return }
        busy = true
        let (_, why) = await hubLoad(hub) { try await $0.deleteJournal(id) }
        busy = false; problem = why
        if why == nil { changed(); dismiss() }
    }
    private func add(_ item: PhotosPickerItem) async {
        guard let e = entry else { return }
        busy = true; note = nil
        defer { busy = false; chosen = nil }
        guard let data = try? await item.loadTransferable(type: Data.self), let small = PictureSize.fit(data) else { problem = "That picture could not be read."; return }
        let (now, why) = await hubLoad(hub) { client -> JournalEntry in
            _ = try await client.uploadJournalImageJSON(e.id, image: try JournalScreenshot(bytes: small))
            return try await client.journalEntry(e.id)
        }
        problem = why
        // Only the pictures: notes still being typed are kept.
        if let now { entry?.pictures = now.pictures; note = "\u{2713} Screenshot added." }
    }
    private func remove(_ p: JournalPicture) async {
        busy = true
        let (_, why) = await hubLoad(hub) { try await $0.removeJournalPicture(p.id) }
        busy = false; problem = why
        if why == nil { entry?.pictures.removeAll { $0.id == p.id } }
    }

    /// A picture of the result to send: no account number, balance or ticket is on it.
    @MainActor private func drawCard() -> Image? {
        let t = row.trade
        guard t.entry > 0, t.exit > 0 else { return nil }
        let drawn = ImageRenderer(content: TradeCard(brand: hub.brandName, market: marketName(model.markets.label(t.symbol)), trade: t, digits: digits, currency: currency, offset: offset))
        drawn.scale = 3
        return drawn.cgImage.map { Image(decorative: $0, scale: 3) }
    }
}

private struct TradeCard: View {
    var brand: String
    var market: String
    var trade: ClosedTrade
    var digits: Int
    var currency: String
    var offset: Int64

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(brand).font(.system(size: 15, weight: .semibold))
            Text("\(Format.directionTag(trade.side)) \(market)").font(.system(size: 22, weight: .bold))
            Text(Format.money(trade.net, currency: currency)).font(.system(size: 34, weight: .bold)).foregroundStyle(Theme.tone(Tone(trade.net)))
            Text("In at \(Format.number(trade.entry, digits: digits)), out at \(Format.number(trade.exit, digits: digits))").font(.system(size: 15))
            Text("\(Format.brokerTime(trade.closeTime, offsetSeconds: offset, pattern: "d MMM yyyy")), held \(HeldWords.between(trade.openTime, trade.closeTime)). \(trade.closeWords)").font(.system(size: 13)).foregroundStyle(Theme.textMuted)
        }
        .foregroundStyle(Theme.text)
        .padding(24)
        .frame(width: 360, alignment: .leading)
        .background(Theme.background)
    }
}

struct JournalPictureView: View {
    @EnvironmentObject private var hub: HubModel
    var id: Int64
    var owner: Int64?
    @State private var image: Image?
    @State private var problem: String?

    init(id: Int64, owner: Int64?) { self.id = id; self.owner = owner }

    var body: some View {
        Group {
            if let image { image.resizable().scaledToFit().frame(maxWidth: .infinity).clipShape(RoundedRectangle(cornerRadius: Theme.Radius.control)).accessibilityLabel("Screenshot") }
            else if let problem { ProblemLine(problem) } else { ProgressView().frame(maxWidth: .infinity, minHeight: 80) }
        }
        .task(id: id) {
            let (shot, why) = await hubLoad(hub) { try await $0.journalImageData(owner, id: id) }
            problem = why
            if let shot, let drawn = PictureSize.picture(shot.bytes) { image = Image(decorative: drawn, scale: 1) } else if why == nil { problem = "This screenshot could not be shown." }
        }
    }
}

struct JournalNotesFields: View {
    @Binding var notes: JournalNotes
    init(notes: Binding<JournalNotes>) { _notes = notes }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            TextField("Notes", text: $notes.notes, axis: .vertical).lineLimit(4...12).fieldBox()
            TextField("Set-up, like Breakout", text: $notes.setup).fieldBox()
            Picker("Result", selection: $notes.result) { ForEach(JournalNotes.results) { Text($0.label).tag($0.value) } }.frame(minHeight: Theme.minTap)
            DisclosureGroup("Mindset, feelings and tags") {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    mind("Mindset before", $notes.before)
                    mind("Mindset after", $notes.after)
                    Text("1 is rattled, 5 is calm and clear.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    TextField("How you felt, with commas between", text: $notes.feelings).fieldBox()
                    TextField("Tags, with commas between", text: $notes.tags).fieldBox()
                }
                .padding(.top, Theme.Space.s)
            }
        }
    }
    private func mind(_ label: String, _ value: Binding<Int?>) -> some View {
        Picker(label, selection: value) {
            Text("Not rated").tag(Int?.none)
            ForEach(1...5, id: \.self) { Text("\($0)").tag(Int?.some($0)) }
        }
        .frame(minHeight: Theme.minTap)
    }
}

struct TypedTradeFields: View {
    @Binding var trade: TypedTrade
    init(trade: Binding<TypedTrade>) { _trade = trade }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            TextField("Market, like XAUUSD", text: $trade.symbol).allCapitals().fieldBox()
            ChoiceBar(options: [(value: "buy", label: "\u{25B2} Buy"), (value: "sell", label: "\u{25BC} Sell")], selection: $trade.side)
            pair("Lots", $trade.lots, "MT5 account", $trade.account)
            pair("Open price", $trade.open, "Close price", $trade.close)
            pair("Stop", $trade.stop, "Target", $trade.target)
            // Its own keyboard: the number pad has no minus.
            VStack(alignment: .leading, spacing: 2) {
                Text("Result in money, after costs. A loss starts with a minus.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                TextField("Result in money", text: $trade.profit).fieldBox()
            }
            DatePicker("Opened", selection: $trade.opened)
            SwitchRow("It has closed", isOn: $trade.isClosed)
            if trade.isClosed { DatePicker("Closed", selection: $trade.closed) }
        }
    }
    private func pair(_ a: String, _ x: Binding<String>, _ b: String, _ y: Binding<String>) -> some View {
        HStack(spacing: Theme.Space.s) { box(a, x); box(b, y) }
    }
    private func box(_ label: String, _ text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            TextField(label, text: text).keys(.decimal).fieldBox()
        }
    }
}

struct LogTradeSheet: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    var saved: () -> Void
    @State private var trade = TypedTrade(now: Date())
    @State private var notes = JournalNotes()
    @State private var problem: String?
    @State private var busy = false

    init(saved: @escaping () -> Void) { self.saved = saved }

    var body: some View {
        JournalSheet(title: "Log a trade", close: "Cancel") {
            Text("A trade from another account or platform. It is a note only: nothing is sent to a broker.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            Card("The trade") { TypedTradeFields(trade: $trade) }
            Card("Your notes") { JournalNotesFields(notes: $notes) }
            if let problem { ProblemLine(problem) }
            WideButton(busy ? "Logging\u{2026}" : "Log this trade", .main) { Task { await log() } }.disabled(busy)
        }
    }
    private func log() async {
        switch trade.fields() {
        case let .failure(why): problem = why.message
        case let .success(fields):
            busy = true
            let (made, why) = await hubLoad(hub) { try await $0.logTrade(fields, notes) }
            busy = false; problem = why
            if made != nil { saved(); dismiss() }
        }
    }
}

/// A sheet of the journal: a title, a way out, and what is on it.
private struct JournalSheet<Content: View>: View {
    @Environment(\.dismiss) private var dismiss
    var title: String
    var close: String
    @ViewBuilder var content: () -> Content

    init(title: String, close: String = "Done", @ViewBuilder content: @escaping () -> Content) { self.title = title; self.close = close; self.content = content }

    var body: some View {
        NavigationStack {
            ScrollView { VStack(alignment: .leading, spacing: Theme.Space.l) { content() }.padding(Theme.Space.l).frame(maxWidth: .infinity, alignment: .leading) }
                .hidesKeyboardOnScroll()
                .background(Theme.background)
                .navigationTitle(title)
                .smallTitle()
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button(close) { dismiss() } } }
        }
        .sheetRoom(width: 560, height: 700)
    }
}

struct JournalBalancesSheet: View {
    @EnvironmentObject private var hub: HubModel
    var changed: () -> Void
    @State private var saved: [JournalBalance]?
    @State private var problem: String?
    @State private var login = ""
    @State private var amount = ""
    @State private var currency = ""
    @State private var busy = false

    init(changed: @escaping () -> Void) { self.changed = changed }

    var body: some View {
        JournalSheet(title: "Starting balances") {
            Text("What each MT5 account started with. Your journal\u{2019}s balance is counted from it. It changes nothing at your broker.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            if let problem { ProblemLine(problem) }
            if let saved {
                let others = hub.accounts.map(\.login).filter { l in !saved.contains { $0.account == l } }
                ForEach(saved) { b in
                    Card("MT5 \(b.account)", note: "Starts at \(Format.number(b.amount)) \(b.currency)") {
                        HStack {
                            Button("Change") { login = String(b.account); amount = Format.volume(b.amount); currency = b.currency }.buttonStyle(.bordered)
                            Button("Remove", role: .destructive) { Task { await act { try await $0.removeJournalBalance(b.account) } } }.buttonStyle(.borderless)
                        }
                        .frame(minHeight: Theme.minTap)
                        .disabled(busy)
                    }
                }
                Card("Set a balance") {
                    if !others.isEmpty { Chips(options: others.map { (value: String($0), label: "MT5 \($0)") }, picked: { $0 == login }) { login = $0 } }
                    TextField("MT5 account number", text: $login).keys(.decimal).fieldBox()
                    TextField("Starting balance", text: $amount).keys(.decimal).fieldBox()
                    TextField("Currency, like GBP", text: $currency).allCapitals().fieldBox()
                    WideButton(busy ? "Saving\u{2026}" : "Save", .main) { Task { await save() } }.disabled(busy)
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) } else { WideButton("Try again") { Task { await load() } } }
        }
        .task { await load() }
    }
    private func load() async { let (now, why) = await hubLoad(hub) { try await $0.journalBalances() }; if let now { saved = now }; problem = why }
    private func act(_ work: @escaping (HubClient) async throws -> Void) async {
        busy = true
        let (_, why) = await hubLoad(hub, work)
        busy = false
        if let why { problem = why } else { await load(); changed() }
    }
    private func save() async {
        let unit = currency.trimmingCharacters(in: .whitespaces).uppercased(), typed = amount.trimmingCharacters(in: .whitespaces)
        guard let number = Int64(login.trimmingCharacters(in: .whitespaces)), number > 0 else { problem = "Type the MT5 account number."; return }
        guard !typed.isEmpty, let n = TypedNumber.read(typed) else { problem = "Type the starting balance."; return }
        guard unit.count == 3 else { problem = "Type the currency\u{2019}s three letters, like GBP."; return }
        await act { try await $0.setJournalBalance(JournalBalance(account: number, amount: n, currency: unit)) }
        if problem == nil { login = ""; amount = ""; currency = "" }
    }
}

struct JournalSharingSheet: View {
    @EnvironmentObject private var hub: HubModel
    @State private var shares: JournalShares?
    @State private var people: [JournalPerson] = []
    @State private var problem: String?
    @State private var asking: Ask?
    @State private var reading: JournalPerson?
    @State private var busy = false

    private struct Ask: Identifiable { var person: JournalPerson; var on: Bool; var id: Int64 { person.id } }

    init() {}

    var body: some View {
        JournalSheet(title: "Share your journal") {
            Text("Let a coach or trader at \(hub.brandName) read your journal. They cannot change it, and you can stop at any time.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            if let problem { ProblemLine(problem) }
            if let shares {
                Card("Reading your journal", note: shares.readers.isEmpty ? "Nobody. Your journal is private to you." : nil) {
                    ForEach(shares.readers) { p in line(p, "Stop sharing\u{2026}") { asking = Ask(person: p, on: false) } }
                }
                let offered = people.filter { p in !shares.readers.contains { $0.id == p.id } }
                Card("Share with", note: offered.isEmpty ? "There is nobody to share with yet." : nil) {
                    ForEach(offered) { p in line(p, "Share\u{2026}") { asking = Ask(person: p, on: true) } }
                }
                Card("Shared with you", note: shares.toMe.isEmpty ? "When someone shares their journal with you, it shows here." : nil) {
                    ForEach(shares.toMe) { p in line(p, "Read") { reading = p } }
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) } else { WideButton("Try again") { Task { await load() } } }
        }
        .task { await load() }
        .confirmationDialog(asking.map { $0.on ? "Share your journal with \($0.person.label)?" : "Stop sharing with \($0.person.label)?" } ?? "",
                            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking) { ask in
            Button(ask.on ? "Share" : "Stop sharing", role: ask.on ? nil : .destructive) { Task { await set(ask) } }
            Button("Cancel", role: .cancel) {}
        } message: { ask in Text(ask.on ? "They can read every trade, note and screenshot in it." : "They can no longer read it. You can share it again later.") }
        .sheet(item: $reading) { SharedJournalSheet(owner: $0).environmentObject(hub) }
    }
    private func line(_ p: JournalPerson, _ action: String, _ go: @escaping () -> Void) -> some View {
        HStack { Text(p.label).textRole(.bodyL); Spacer(); Button(action, action: go).buttonStyle(.bordered).disabled(busy) }.frame(minHeight: Theme.minTap)
    }
    private func load() async {
        let (now, why) = await hubLoad(hub) { try await $0.journalShares() }
        problem = why
        if let now { shares = now }
        let (found, reason) = await hubLoad(hub) { try await $0.journalReaders() }
        if let found { people = found } else if problem == nil { problem = reason }
    }
    private func set(_ ask: Ask) async {
        busy = true
        let (_, why) = await hubLoad(hub) { try await $0.shareJournal(ask.person.id, on: ask.on) }
        busy = false
        if let why { problem = why } else { await load() }
    }
}

private struct SharedJournalSheet: View {
    @EnvironmentObject private var hub: HubModel
    var owner: JournalPerson
    @State private var found: SharedJournal?
    @State private var problem: String?

    init(owner: JournalPerson) { self.owner = owner }

    var body: some View {
        JournalSheet(title: "\(owner.label)\u{2019}s journal") {
            if let found {
                Card("Result", note: "Shared with you to read. Only they can change it.") {
                    HStack {
                        Metric(label: "Trades", value: "\(found.trades)")
                        Metric(label: "Won", value: "\(found.wins)")
                        Metric(label: "Lost", value: "\(found.losses)")
                    }
                    MoneyText(value: found.net, currency: found.currency, role: .titleM)
                }
                if found.entries.isEmpty { EmptyCard(title: "No trades yet", message: "This journal has no trades in it.") }
                ForEach(found.entries) { e in
                    Card(e.line, note: [DayWords.when(e.closedMs ?? e.openedMs), e.setup, e.resultWords].filter { !$0.isEmpty }.joined(separator: ", ")) {
                        if let profit = e.profit { MoneyText(value: profit, currency: "", role: .titleM) }
                        if !e.notes.isEmpty { Text(e.notes).textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                        ForEach(e.pictures) { JournalPictureView(id: $0.id, owner: owner.id) }
                    }
                }
            } else if let problem { ProblemLine(problem); WideButton("Try again") { Task { await load() } } } else { ProgressView().frame(maxWidth: .infinity) }
        }
        .task { await load() }
    }
    private func load() async {
        let (now, why) = await hubLoad(hub) { try await $0.sharedJournal(owner, tzMinutes: TimeZone.current.secondsFromGMT() / 60) }
        problem = why
        if let now { found = now }
    }
}
