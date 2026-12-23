import DeskKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

// Admin: the brand itself, and the platform's own lists.

struct AdminBrandingView: View {
    @EnvironmentObject private var hub: HubModel
    var seat: AdminSeat
    var changed: () -> Void
    @State private var name = ""
    @State private var accent = ""
    @State private var signUp = "closed"
    @State private var on: Set<String> = []
    @State private var ready = false
    @State private var logo: PhotosPickerItem?

    var body: some View {
        AdminPage(title: "Branding") {
            Card {
                AdminField("Name", $name)
                AdminField("Colour, such as #d9a441", $accent, hint: "Used on the website and the sign-in page. The apps keep the colours they were built with.", keys: .letters)
                Text("Who can sign up").textRole(.titleS)
                ChoiceBar(options: [(value: "open", label: "Anyone"), (value: "closed", label: "Only people you add")], selection: $signUp)
            }
            if seat.powers.owner {
                Card("What members have", note: "Turning one off hides it from everyone in the brand.") {
                    ForEach(AdminBrand.switches, id: \.key) { s in
                        SwitchRow(s.label, isOn: Binding(get: { on.contains(s.key) }, set: { if $0 { on.insert(s.key) } else { on.remove(s.key) } }))
                    }
                }
            }
            AdminAct("Save", .main, ask: "Everyone in \(seat.powers.brand.name) sees the change.", done: "Saved") {
                try await seat.desk.saveBrand(name: name, accent: accent, registration: signUp, on: seat.powers.owner ? on : nil)
                changed()
                if seat.desk.tenant == nil { await hub.loadBrand() }
            }
            Card("Logo", note: "PNG, JPEG or WebP, 256 KB or less.") {
                PhotosPicker(selection: $logo, matching: .images) { Text("Choose a logo").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
                if let logo {
                    AdminAct("Use this logo", .main, done: "Saved") {
                        guard let bytes = try await logo.loadTransferable(type: Data.self) else { throw ConnectionProblem("That picture could not be read.") }
                        try await seat.desk.setLogo(bytes)
                        if seat.desk.tenant == nil { await hub.loadBrand() }
                    }
                }
            }
        }
        .onAppear {
            guard !ready else { return }
            ready = true
            let b = seat.powers.brand
            name = b.name; accent = b.accent; signUp = b.registration.isEmpty ? "closed" : b.registration; on = b.on
        }
    }
}

struct AdminBotView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "Telegram bot") {
            AdminLoad { try await seat.desk.bot() } content: { bot, again in BotForm(seat: seat, bot: bot, groups: bot.groups, again: again).id(bot.version) }
        }
    }
}

private struct BotForm: View {
    var seat: AdminSeat
    var bot: BotSettings
    @State var groups: [BotGroup]
    var again: () -> Void
    @State private var token = BotSettings.Token.keep
    @State private var secret = ""

    var body: some View {
        Card(bot.username.isEmpty ? "No bot yet" : "@\(bot.username)") {
            ChoiceList(options: BotSettings.Token.allCases.map { (value: $0, label: $0.label) }, selection: Binding(get: { token }, set: { token = $0; secret = "" }))
            if token == .change {
                SecureField("Bot token", text: $secret).fieldBox()
                Text("It is kept private and never shown again.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            if token == .clear { ProblemLine("This removes the bot and every signal group.") }
        }
        if token != .clear {
            ForEach($groups) { $g in
                Card(g.title.isEmpty ? "Signal group" : g.title) {
                    AdminField("Chat ID", $g.chat, hint: "A whole number, often starting with a minus.", keys: .times)
                    AdminField("Title", $g.title)
                    AdminField("Invite link", $g.invite, hint: "Starts with https://t.me/.", keys: .address)
                    WideButton("Take this group off the list", .danger) { groups.removeAll { $0.id == g.id } }
                }
            }
            if groups.count < 100 { WideButton("Add a group") { groups.append(BotGroup()) } }
        }
        AdminAct("Save the bot", token == .clear ? .danger : .main,
                 ask: token == .clear ? "The bot and every signal group are removed." : "\(token == .change ? "The token is replaced. " : "")Signals go to \(groups.count) \(groups.count == 1 ? "group" : "groups").") {
            defer { secret = "" }
            try await seat.desk.saveBot(groups, token: token, secret: secret, version: bot.version)
            again()
        }
        WideButton("Read the settings again") { again() }
    }
}

struct AdminAuditView: View {
    var seat: AdminSeat
    var platform: Bool
    @State private var before: Int64?
    var body: some View {
        AdminPage(title: platform ? "Platform audit" : "Audit log") {
            if before != nil { WideButton("Back to the newest") { before = nil } }
            AdminLoad(key: "\(before ?? 0)") { try await seat.desk.audit(platform: platform, before: before) } content: { list, _ in
                if list.isEmpty { AdminEmpty("Nothing here.") } else {
                    Card { ForEach(list) { a in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(a.title).textRole(.titleS)
                            Text([a.target, a.who, platform ? a.brand : "", DayWords.when(a.atMs)].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        }
                    } }
                }
                if list.count == 100 { WideButton("Older") { before = list.last?.id } }
            }
        }
    }
}

// MARK: - every brand

struct AdminBrandsView: View {
    var seat: AdminSeat
    @State private var id = ""
    @State private var name = ""
    @State private var accent = "#d9a441"

    var body: some View {
        AdminPage(title: "All brands") {
            AdminLoad { try await seat.desk.brands() } content: { list, again in
                Card { ForEach(list) { b in
                    AdminRow(title: b.name, line: "\(b.id) \u{00B7} \(b.active ? "\u{2713} On" : "\u{2715} Suspended") \u{00B7} \(b.channels.count) \(b.channels.count == 1 ? "channel" : "channels")") { AdminBrandView(seat: seat, brand: b, changed: again) }
                } }
                Card("Add a brand") {
                    AdminField("Name", $name)
                    AdminField("Brand ID", $id, hint: "Small letters and digits. It cannot be changed later.", keys: .letters)
                    if id.isEmpty, !AdminBrand.idFrom(name).isEmpty { WideButton("Use \(AdminBrand.idFrom(name))") { id = AdminBrand.idFrom(name) } }
                    AdminField("Colour, such as #d9a441", $accent, keys: .letters)
                    AdminAct("Make the brand", .main, ask: "\(name) is made with the ID \(id).", done: "Made") { try await seat.desk.addBrand(id: id, name: name, accent: accent); id = ""; name = ""; again() }
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || id.isEmpty)
                }
            }
        }
    }
}

private struct AdminBrandView: View {
    var seat: AdminSeat
    @State var brand: AdminBrand
    var changed: () -> Void
    @State private var name = ""
    @State private var email = ""
    @State private var password: String?
    @State private var host = ""
    @State private var note: String?

    var body: some View {
        AdminPage(title: brand.name) {
            Card(brand.name, note: brand.id) {
                KeyValueRow(key: "State", value: brand.active ? "\u{2713} On" : "\u{2715} Suspended")
                KeyValueRow(key: "Channels", value: brand.channels.isEmpty ? "None" : brand.channels.joined(separator: ", "))
                if !brand.platform {
                    AdminAct(brand.active ? "Suspend this brand" : "Switch this brand on", brand.active ? .danger : .plain,
                             ask: brand.active ? "Nobody in \(brand.name) can sign in or get signals until you switch it on again." : "Everyone in \(brand.name) can sign in and get signals again.") {
                        try await seat.desk.setBrand(brand.id, active: !brand.active); brand.status = brand.active ? "suspended" : "active"; changed()
                    }
                }
            }
            Card("Add an owner") {
                AdminField("Name", $name)
                AdminField("Email", $email, keys: .email)
                AdminAct("Make the owner\u{2019}s login", .main, ask: "\(email) can manage everything in \(brand.name).", done: "Made") { password = try await seat.desk.addOwner(brand.id, name: name, email: email) }
                    .disabled(name.isEmpty || !email.contains("@"))
            }
            if let password { NewPassword(password: password) }
            AdminLoad { try await seat.desk.domains(brand.id) } content: { d, again in
                Card("Web addresses", note: d.target.isEmpty ? nil : "Point a CNAME record at \(d.target), then add the address here and check it.") {
                    if !d.fixed.isEmpty { KeyValueRow(key: "Set on the server", value: d.fixed.joined(separator: ", ")) }
                    if d.domains.isEmpty { AdminEmpty("None added yet.") }
                    ForEach(d.domains) { a in
                        KeyValueRow(key: a.id, value: a.verified ? "\u{2713} Working" : "\u{25CB} Not checked yet")
                        AdminAct("Check it") { note = try await seat.desk.checkDomain(brand.id, a.id); again() }
                        AdminAct("Remove it", .danger, ask: "\(a.id) stops opening \(brand.name).") { try await seat.desk.removeDomain(brand.id, a.id); again() }
                    }
                    if let note { Text(note).textRole(.bodyM) }
                    AdminField("New address, such as app.example.com", $host, keys: .address)
                    AdminAct("Add it", .main) { try await seat.desk.addDomain(brand.id, host); host = ""; again() }.disabled(!host.contains("."))
                }
            }
        }
    }
}

// MARK: - partners

struct AdminPartnersView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "White label and partners") {
            AdminLoad { try await seat.desk.partners() } content: { book, again in
                Card("Brands asking to join") {
                    if book.applications.isEmpty { AdminEmpty("No one has applied yet. You are emailed about each application.") }
                    ForEach(book.applications) { a in
                        AdminRow(title: a.brand, line: "\(PartnerApplication.statusWords(a.status)) \u{00B7} \(DayWords.when(a.atMs))") {
                            ApplicationView(seat: seat, a: a, payments: book.payments.filter { $0.application == a.id }, changed: again)
                        }
                    }
                }
                Heading("Partners")
                if book.partners.isEmpty { AdminEmpty("No one has asked to be a partner yet.") }
                ForEach(book.partners) { p in partner(p, book, again) }
            }
        }
    }

    private func partner(_ p: PartnerPerson, _ book: PartnerBook, _ again: @escaping () -> Void) -> some View {
        Card(p.title, note: "\(PartnerApplication.statusWords(p.status)) \u{00B7} code \(p.code) \u{00B7} \(p.email)") {
            if !p.website.isEmpty { KeyValueRow(key: "Website", value: p.website) }
            if let up = book.partners.first(where: { $0.id == p.upline }) { KeyValueRow(key: "Introduced by", value: "partner \(up.code)") }
            if p.status == "waiting" {
                AdminAct("Approve", .main, ask: "\(p.title) can sell for commission, and is emailed their code.") { try await seat.desk.decide(p, "approved"); again() }
                AdminAct("Turn down", .danger, ask: "\(p.title) is emailed straight away.") { try await seat.desk.decide(p, "rejected"); again() }
            } else {
                KeyValueRow(key: "Earned", value: Pence.words(p.earned))
                KeyValueRow(key: "Owed", value: Pence.words(p.owed))
            }
            if p.owed > 0 { AdminAct("Mark \(Pence.words(p.owed)) as paid", ask: "Have you paid \(p.title)? This only records it.") { try await seat.desk.markPaid(p); again() } }
            if p.status == "approved", p.owed <= 0 { AdminAct("Close their account", .danger, ask: "Their partner account closes and their details are removed.") { try await seat.desk.decide(p, "closed"); again() } }
        }
    }
}

private struct ApplicationView: View {
    var seat: AdminSeat
    var a: PartnerApplication
    var payments: [PartnerPayment]
    var changed: () -> Void
    @State private var brand = ""
    @State private var host = ""
    @State private var reference = ""
    @State private var amount = ""
    @State private var paid = Date()
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        AdminPage(title: a.brand) {
            Card(a.brand, note: PartnerApplication.statusWords(a.status)) {
                Text(a.plan).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                KeyValueRow(key: a.contact, value: a.email)
                if !a.website.isEmpty { KeyValueRow(key: "Website", value: a.website) }
                if !a.introducedBy.isEmpty { KeyValueRow(key: "Partner code", value: a.introducedBy) }
                if !a.message.isEmpty { Text(a.message).textRole(.bodyL).fixedSize(horizontal: false, vertical: true) }
            }
            if a.status == "waiting" {
                Card("Decide") {
                    AdminField("Brand ID", $brand, hint: "Small letters and digits. It cannot be changed later.", keys: .letters)
                    AdminAct("Approve", .main, ask: "This makes the brand \(a.brand) (\(brand)) and an owner login for \(a.email), who is emailed straight away.") { try await seat.desk.approve(a, brand: brand); changed(); dismiss() }
                    AdminAct("Turn down", .danger, ask: "\(a.email) is emailed straight away.") { try await seat.desk.turnDown(a); changed(); dismiss() }
                }
            }
            if a.status == "approved" {
                Card("Web address", note: "Brand ID \(a.tenant). Point the address\u{2019}s DNS and the server\u{2019}s route here first. Saving opens the brand there.") {
                    AdminField("Address", $host, hint: "Leave it empty to take the address away.", keys: .address)
                    AdminAct("Save the address", .main, ask: host.isEmpty ? "\(a.brand) loses its web address." : "\(a.brand) opens at \(host), and \(a.email) is emailed.", done: "Saved") { try await seat.desk.setAddress(a, host); changed() }
                }
                Card("Payments", note: "Money is collected outside the platform. This only records it.") {
                    if payments.isEmpty { AdminEmpty("None recorded.") }
                    ForEach(payments) { p in
                        KeyValueRow(key: "\(DayWords.shortDay(DayWords.date(p.paidMs))), \(p.reference)", value: Pence.words(p.amount) + (p.refunded ? ", given back" : ""))
                        if !p.refunded { AdminAct("It was given back", .danger, ask: "Any commission on it is taken back too.") { try await seat.desk.refund(p); changed(); dismiss() } }
                    }
                    AdminField("Invoice or bank reference", $reference)
                    AdminField("Amount in pounds, without tax", $amount, keys: .decimal)
                    DatePicker("Paid on", selection: $paid, in: ...Date(), displayedComponents: .date)
                    let pence = Pence.read(amount) ?? 0
                    AdminAct("Record the payment", .main, ask: "Has \(a.brand) really paid \(Pence.words(pence))? Commission is worked out from this.") {
                        try await seat.desk.recordPayment(a, reference: reference, pence: pence, paid: paid); changed(); dismiss()
                    }
                    .disabled(pence <= 0 || reference.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .onAppear { if brand.isEmpty { brand = AdminBrand.idFrom(a.brand); host = a.address } }
    }
}

// MARK: - every channel

struct AdminPlatformChannelsView: View {
    @EnvironmentObject private var hub: HubModel
    var seat: AdminSeat
    @State private var picking = false
    @State private var file: Data?
    @State private var imported: Int?
    @State private var problem: String?
    @State private var find = ""

    var body: some View {
        AdminPage(title: "All channels") {
            Text("Each topic of a forum group is a channel of its own. New ones start switched off.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            TextField("Find a channel", text: $find).asTyped().autocorrectionDisabled().fieldBox()
            AdminLoad { try await seat.desk.channels() } content: { list, again in
                let shown = find.isEmpty ? list : list.filter { "\($0.name) \($0.symbol) \($0.place(list))".localizedCaseInsensitiveContains(find) }
                if shown.isEmpty { AdminEmpty("No channels match.") } else {
                    Card { ForEach(shown) { c in
                        AdminRow(title: c.name, line: [c.on ? "\u{2713} On" : "\u{2715} Off", c.place(list), c.symbol].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")) { PlatformChannelView(seat: seat, channel: c, changed: again) }
                    } }
                }
                Card("Bring channels from the desk", note: "The desk\u{2019}s exported settings or channels file. Channels already here stay on or off as they are.") {
                    WideButton("Choose the file") { imported = nil; problem = nil; picking = true }
                    if let problem { ProblemLine(problem) }
                    if let file { AdminAct("Bring them in", .main) { imported = try await seat.desk.importChannels(file); self.file = nil; again() } }
                    if let imported { Text(imported > 0 ? "\u{2713} \(imported) channels added or changed." : "\u{25B3} No channels were found in that file.").textRole(.titleS) }
                }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.json]) { result in
            do {
                let url = try result.get(), open = url.startAccessingSecurityScopedResource()
                defer { if open { url.stopAccessingSecurityScopedResource() } }
                file = try Data(contentsOf: url)
            } catch { file = nil; problem = HubWords.problem(error, brand: hub.brandName) }
        }
    }
}

private struct PlatformChannelView: View {
    var seat: AdminSeat
    @State var channel: PlatformChannel
    var changed: () -> Void
    @State private var name = ""
    @State private var symbol = ""
    @State private var brand = ""
    @State private var label = ""
    @State private var brands: [AdminBrand] = []
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        AdminPage(title: channel.name) {
            Card(channel.on ? "\u{2713} On" : "\u{2715} Off", note: "Number \(String(channel.id))") {
                AdminAct(channel.on ? "Switch it off" : "Switch it on", channel.on ? .danger : .main, ask: "This changes signals for every brand that has \(channel.name).") {
                    try await seat.desk.setChannel(channel.id, on: !channel.on); channel.on.toggle(); changed()
                }
            }
            Card {
                AdminField("Name", $name)
                AdminField("Usual market", $symbol, hint: "Used when a signal does not name one.", keys: .letters)
                AdminAct("Save", .main, done: "Saved") { try await seat.desk.changeChannel(channel.id, name: name, symbol: symbol); changed() }
            }
            if seat.can("channels.offer") {
                Card("Brands") {
                    if brands.isEmpty { AdminField("Brand ID", $brand, keys: .letters) } else {
                        Picker("Brand", selection: $brand) { Text("Choose one").tag(""); ForEach(brands) { Text($0.name).tag($0.id) } }.longPicker().frame(minHeight: Theme.minTap)
                    }
                    AdminField("Name their members see", $label)
                    AdminAct("Offer it", .main, done: "Offered") { try await seat.desk.offer(channel.id, to: brand, label: label); changed() }.disabled(brand.isEmpty)
                    AdminAct("Take it back", .danger, ask: "Nobody in that brand gets \(channel.name) any more.", done: "Taken back") { try await seat.desk.withdraw(channel.id, from: brand); changed() }.disabled(brand.isEmpty)
                }
            }
            AdminAct("Remove this channel", .danger, ask: "It goes from every list, and nothing it posts is read or sent again. Its past signals are kept.") { try await seat.desk.removeChannel(channel.id); changed(); dismiss() }
        }
        .onAppear { if name.isEmpty { name = channel.name; symbol = channel.symbol } }
        .task { if seat.can("tenants.manage"), let list = try? await seat.desk.brands() { brands = list } }
    }
}
