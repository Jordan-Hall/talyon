import DeskKit
import SwiftUI
import UniformTypeIdentifiers

/// A brand's administration inside the app: only the parts the signed-in role
/// may use. The hub checks every call again; a refusal is shown in its own words.
struct HubAdminView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var find = ""
    @State private var powers: AdminPowers?
    @State private var brands: [AdminBrand] = []
    /// The brand being managed when it is not your own.
    @State private var acting: String?
    @State private var problem: String?

    private var seat: AdminSeat? {
        guard let client = hub.client, var powers else { return nil }
        if let acting {
            guard let other = brands.first(where: { $0.id == acting }) else { return nil }
            powers.brand = other
        }
        return AdminSeat(desk: AdminDesk(client, tenant: acting), powers: powers)
    }

    private var sections: [HubAdminSection] {
        guard let powers else { return [] }
        let words = find.lowercased().split(separator: " ")
        return HubAdminSection.visible(Array(powers.held)).filter { s in
            // The platform's own lists belong to no one brand.
            (acting == nil || s.group != "Platform") && words.allSatisfy { "\(s.title) \(s.group) \(s.purpose)".lowercased().contains($0) }
        }
    }

    var body: some View {
        MemberPage(why: "Admin is for the brand\u{2019}s team.") {
            if let problem { ProblemLine(problem); WideButton("Try again") { Task { await load() } } }
            if let powers {
                Card("Managing \(seat?.powers.brand.name ?? powers.brand.name)", note: acting == nil ? "Your team, members and brand settings." : "You are working in another brand. Changes apply to it.") {
                    if powers.otherBrands, brands.count > 1 {
                        Picker("Brand", selection: $acting) {
                            Text("\(powers.brand.name) (yours)").tag(String?.none)
                            ForEach(brands.filter { $0.id != powers.brand.id }) { Text($0.name).tag(String?.some($0.id)) }
                        }
                        .longPicker()
                        .frame(minHeight: Theme.minTap)
                    }
                }
                TextField("Search admin", text: $find).asTyped().autocorrectionDisabled().fieldBox()
                let shown = sections
                if shown.isEmpty { AdminEmpty(find.isEmpty ? "Your role has nothing to manage here. An owner can give you more." : "Nothing found for \u{201C}\(find)\u{201D}.") }
                if let seat {
                    ForEach(HubAdminSection.groups, id: \.self) { group in
                        let part = shown.filter { $0.group == group }
                        if !part.isEmpty { Card(group) { ForEach(part) { s in AdminRow(title: s.title, line: s.purpose) { page(s, seat) } } } }
                    }
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .refreshable { await load() }
        .task(id: hub.signedIn) { await load() }
    }

    @ViewBuilder private func page(_ s: HubAdminSection, _ seat: AdminSeat) -> some View {
        switch s {
        case .members: AdminMembersView(seat: seat)
        case .users: AdminUsersView(seat: seat)
        case .roles: AdminRolesView(seat: seat)
        case .accounts: AdminAccountsView(seat: seat)
        case .channels: AdminChannelsView(seat: seat)
        case .profiles: AdminProfilesView(seat: seat)
        case .live: AdminCallsView(seat: seat)
        case .events: AdminEventsView(seat: seat)
        case .traders: AdminTradersView(seat: seat)
        case .training: AdminTrainingView(seat: seat)
        case .branding: AdminBrandingView(seat: seat) { Task { await load() } }
        case .telegram: AdminBotView(seat: seat)
        case .audit: AdminAuditView(seat: seat, platform: false)
        case .brands: AdminBrandsView(seat: seat)
        case .partners: AdminPartnersView(seat: seat)
        case .platformChannels: AdminPlatformChannelsView(seat: seat)
        case .platformAudit: AdminAuditView(seat: seat, platform: true)
        }
    }

    private func load() async {
        guard hub.signedIn, let client = hub.client else { return }
        do {
            let now = try await AdminDesk(client).powers()
            powers = now
            brands = now.otherBrands ? try await AdminDesk(client).brands() : []
            problem = nil
        } catch { if !Task.isCancelled { problem = HubWords.problem(error, brand: hub.brandName) } }
        await hub.refreshAccount()
    }
}

// MARK: - members

private struct AdminMembersView: View {
    var seat: AdminSeat
    @State private var typed = ""
    @State private var find = ""

    var body: some View {
        AdminPage(title: "Members") {
            FindBox("Name, email or number", typed: $typed, find: $find)
            AdminLoad(key: find) { try await seat.desk.members(find) } content: { list, again in
                if seat.can("users.manage") { Card { AdminRow(title: "Add a member", line: "Their contacts and MT5 numbers") { MemberForm(seat: seat, member: nil, changed: again) } } }
                if list.isEmpty { AdminEmpty("No members match.") }
                ForEach(list) { m in
                    Card(m.name.isEmpty ? m.email : m.name, note: [m.email, m.removed ? "\u{2715} Removed" : m.state].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")) {
                        Text(m.receives ? "\u{2713} Receives signals" : "\u{25CB} No signals").textRole(.bodyM)
                        KeyValueRow(key: "MT5", value: m.logins.isEmpty ? "None" : m.logins.joined(separator: ", "))
                        KeyValueRow(key: "WhatsApp", value: m.whatsapp.isEmpty ? "Not set" : m.whatsapp)
                        KeyValueRow(key: "Telegram", value: (m.telegram.isEmpty ? "Not set" : m.telegram) + (m.linked ? ", linked" : ""))
                        if seat.can("users.manage") {
                            AdminRow(title: "Edit") { MemberForm(seat: seat, member: m, changed: again) }
                            AdminAct(m.removed ? "Restore this member" : "Remove this member", m.removed ? .plain : .danger,
                                     ask: m.removed ? "They get their access back." : "They lose their signals and the Telegram groups. You can restore them later.") {
                                try await seat.desk.setMember(m.id, removed: !m.removed); again()
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A search that is sent when it is finished, not at each letter.
struct FindBox: View {
    var prompt: String
    @Binding var typed: String
    @Binding var find: String
    init(_ prompt: String, typed: Binding<String>, find: Binding<String>) { self.prompt = prompt; _typed = typed; _find = find }
    var body: some View {
        HStack {
            TextField(prompt, text: $typed).asTyped().autocorrectionDisabled().fieldBox().onSubmit { find = typed }
            Button("Find") { find = typed }.buttonStyle(.bordered).frame(minHeight: Theme.minTap)
        }
        .onChange(of: typed) { _, now in if now.isEmpty { find = "" } }
    }
}

private struct MemberForm: View {
    var seat: AdminSeat
    var member: AdminMember?
    var changed: () -> Void
    @State private var name = ""
    @State private var email = ""
    @State private var whatsapp = ""
    @State private var telegram = ""
    @State private var accounts = ""
    @State private var password: String?

    var body: some View {
        AdminPage(title: member == nil ? "Add a member" : "Edit member") {
            Card {
                AdminField("Name", $name)
                if member == nil { AdminField("Email", $email, keys: .email) }
                AdminField("WhatsApp", $whatsapp, hint: "The full number, with the country.")
                AdminField("Telegram username", $telegram, keys: .letters)
                if member == nil { AdminField("MT5 account numbers", $accounts, hint: "Put a space or comma between them.", keys: .times) }
                AdminAct("Save", .main, done: "Saved") {
                    if let member { try await seat.desk.changeMember(member.id, name: name, whatsapp: whatsapp, telegram: telegram) }
                    else { password = try await seat.desk.addMember(name: name, email: email, whatsapp: whatsapp, telegram: telegram, accounts: accounts) }
                    changed()
                }
                .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            if let password { NewPassword(password: password) }
        }
        .onAppear { if let member, name.isEmpty { name = member.name; whatsapp = member.whatsapp; telegram = member.telegram } }
    }
}

// MARK: - users

private struct AdminUsersView: View {
    var seat: AdminSeat
    @State private var typed = ""
    @State private var find = ""
    @State private var month = Calendar.current.date(byAdding: .month, value: -1, to: Date()) ?? Date()

    private var monthKey: String {
        let c = Calendar(identifier: .gregorian).dateComponents([.year, .month], from: month)
        return String(format: "%04d-%02d", c.year ?? 2026, c.month ?? 1)
    }

    var body: some View {
        AdminPage(title: "Users") {
            FindBox("Email or name", typed: $typed, find: $find)
            AdminLoad(key: find) { try await seat.desk.users(find) } content: { list, again in
                if seat.can("users.manage") { Card { AdminRow(title: "Add a user", line: "A login, with a role") { UserForm(seat: seat, changed: again) } } }
                if list.isEmpty { AdminEmpty("No users match.") } else {
                    Card { ForEach(list) { u in
                        AdminRow(title: u.title, line: [u.email, u.roleName.isEmpty ? u.role : u.roleName, u.trader ? "trader" : "", u.active ? "" : "\u{2715} switched off"].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")) {
                            AdminUserView(seat: seat, user: u, changed: again)
                        }
                    } }
                }
            }
            Card("Order flow use", note: "Who used it in a month, as a table file.") {
                DatePicker("A day in the month", selection: $month, in: ...Date(), displayedComponents: .date)
                AdminFile(title: "Get \(DayWords.month(month))", name: "order-flow-\(monthKey).csv") { try await seat.desk.orderFlowUse(monthKey) }.id(monthKey)
            }
        }
    }
}

private struct UserForm: View {
    var seat: AdminSeat
    var changed: () -> Void
    @State private var name = ""
    @State private var email = ""
    @State private var telegram = ""
    @State private var role = "customer"
    @State private var roles: [HubRole] = []
    @State private var password: String?

    var body: some View {
        AdminPage(title: "Add a user") {
            Card {
                AdminField("Name", $name)
                AdminField("Email", $email, keys: .email)
                AdminField("Telegram username", $telegram, keys: .letters)
                if !roles.isEmpty {
                    Text("Role").textRole(.titleS)
                    ChoiceList(options: [(value: "customer", label: "Member")] + roles.filter { $0.editableByYou && $0.key != "customer" }.map { (value: $0.key, label: $0.name) }, selection: $role)
                }
                AdminAct("Make the login", .main, done: "Added") { password = try await seat.desk.addUser(name: name, email: email, telegram: telegram, role: role); changed() }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || !email.contains("@"))
            }
            if let password { NewPassword(password: password) }
        }
        .task { if seat.can("users.promote"), let list = try? await seat.desk.roles() { roles = list } }
    }
}

private struct AdminUserView: View {
    var seat: AdminSeat
    @State var user: AdminUser
    var changed: () -> Void
    @State private var role = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        AdminPage(title: user.title) {
            Card(user.title, note: user.email) {
                KeyValueRow(key: "Role", value: user.roleName.isEmpty ? user.role : user.roleName)
                KeyValueRow(key: "Sign-in", value: user.active ? "\u{2713} On" : "\u{2715} Off")
                KeyValueRow(key: "Trader", value: user.trader ? "\u{2713} Yes" : "No")
            }
            if seat.can("users.promote") { roles }
            if seat.can("channels.grant") { channels }
            if seat.can("users.manage") {
                Card("Sign-in") {
                    AdminAct(user.trader ? "Stop listing as a trader" : "List as a trader", ask: user.trader ? "Their profile and shared charts stop showing to members." : "Members see their profile, and they can share charts.") {
                        try await seat.desk.setTrader(user.id, !user.trader); user.trader.toggle(); changed()
                    }
                    AdminAct("Email a password reset", ask: "\(user.email) gets a code to choose a new password.", done: "Sent") { try await seat.desk.sendReset(user.id) }
                    AdminAct("Turn off two-step sign-in", .danger, ask: "Their authenticator, email codes and recovery codes stop working and every device is signed out. Make sure it is really them first.", done: "Turned off") { try await seat.desk.resetTwoStep(user.id) }
                    AdminAct(user.active ? "Switch off this login" : "Switch on this login", user.active ? .danger : .plain, ask: user.active ? "They cannot sign in until you switch it on again." : "They can sign in again.") {
                        try await seat.desk.setActive(user.id, !user.active); user.status = user.active ? "disabled" : "active"; changed()
                    }
                }
            }
            if seat.can("sessions.revoke") { AdminAct("Sign out all their devices", .danger, ask: "They have to sign in again everywhere.", done: "Signed out") { try await seat.desk.signOut(user.id) } }
            if seat.can("push.manage") { devices }
            if seat.can("users.manage") {
                Card("Their data") {
                    AdminFile(title: "Get everything held about them", name: "user-\(user.id)-data.json", ask: "Make sure the request came from them, and send the file to them safely.") { try await seat.desk.userData(user.id) }
                    AdminAct("Erase this user for good", .danger, ask: "This erases their sign-in, name, email, contacts, MT5 numbers, journal, charts, scripts, bookings and alerts. It cannot be undone.") {
                        try await seat.desk.erase(user.id); changed(); dismiss()
                    }
                }
            }
        }
        .onAppear { if role.isEmpty { role = user.role } }
    }

    private var roles: some View {
        AdminLoad { try await seat.desk.roles() } content: { list, _ in
            let offered = list.filter { $0.editableByYou || $0.key == user.role }
            Card("Role", note: "Only roles no higher than yours can be given. It takes effect at their next step.") {
                ChoiceList(options: offered.map { (value: $0.key, label: $0.name) }, selection: $role)
                if role != user.role, !role.isEmpty, let next = offered.first(where: { $0.key == role }) {
                    AdminAct("Change to \(next.name)", .main, ask: "\(user.title) changes from \(user.roleName.isEmpty ? user.role : user.roleName) to \(next.name).") {
                        try await seat.desk.setRole(user.id, role); user.role = role; user.roleName = next.name; changed()
                    }
                }
            }
        }
    }

    private var channels: some View {
        AdminLoad { (offers: try await seat.desk.offers(), access: try await seat.desk.access(user.id)) } content: { got, again in
            Card("Channels", note: got.offers.isEmpty ? "This brand has no channels yet." : "What they receive, and what you have set.") {
                ForEach(got.offers) { o in
                    let given = got.access.given[o.id]
                    VStack(alignment: .leading, spacing: Theme.Space.xs) {
                        Text(o.title).textRole(.titleS)
                        Text("\(got.access.receives.contains(o.id) ? "\u{2713} Receives it" : "\u{25CB} Does not receive it")\(given == false ? ", because you refused it" : "")").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        if given != nil { AdminAct(given == true ? "Take it away" : "Stop refusing it") { try await seat.desk.setAccess(user.id, o.id, nil); again() } }
                        if given != true { AdminAct("Give it") { try await seat.desk.setAccess(user.id, o.id, true); again() } }
                        if given != false { AdminAct("Refuse it", .danger, ask: "They will not get \(o.title), even if their account would normally receive it.") { try await seat.desk.setAccess(user.id, o.id, false); again() } }
                    }
                }
            }
        }
    }

    private var devices: some View {
        AdminLoad { try await seat.desk.devices(user.id) } content: { list, again in
            Card("Devices that get messages") {
                if list.isEmpty { AdminEmpty("None.") }
                ForEach(list) { d in
                    KeyValueRow(key: d.kind, value: "Added \(DayWords.when(d.addedMs))")
                    AdminAct("Remove it", .danger, ask: "It stops getting messages until they sign in on it again.") { try await seat.desk.removeDevice(user.id, d.id); again() }
                }
            }
        }
    }
}

// MARK: - roles

private struct AdminRolesView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "Roles") {
            AdminLoad { try await seat.desk.roles() } content: { list, again in
                Card { AdminRow(title: "Add a role", line: "Choose what it may do") { RoleForm(seat: seat, role: nil, changed: again) } }
                ForEach(list) { r in
                    Card(r.name, note: "\(r.users) \(r.users == 1 ? "person" : "people")") {
                        Text(r.capabilities.isEmpty ? "No team powers." : r.capabilities.map(PowerWords.label).joined(separator: ", ") + ".").textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                        if r.editableByYou {
                            AdminRow(title: "Edit") { RoleForm(seat: seat, role: r, changed: again) }
                            if !r.builtin { AdminAct("Delete this role", .danger, ask: "Only a role nobody has can be deleted.") { try await seat.desk.removeRole(r.key); again() } }
                        }
                    }
                }
            }
        }
    }
}

private struct RoleForm: View {
    var seat: AdminSeat
    var role: HubRole?
    var changed: () -> Void
    @State private var key = ""
    @State private var name = ""
    @State private var powers: Set<String> = []
    @State private var ready = false

    private var fixed: Bool { role?.key == "customer" && role?.builtin == true }

    var body: some View {
        AdminPage(title: role == nil ? "Add a role" : "Edit role") {
            Card {
                AdminField("Name", $name)
                if role == nil { AdminField("Key", $key, hint: "Small letters, digits and underscores. It cannot be changed later.", keys: .letters) }
            }
            Card("What it may do", note: fixed ? "The sign-up role never has team powers. Make another role to give some." : "You can only give what you have.") {
                if !fixed {
                    ForEach(PowerWords.offered(seat.powers.held, platform: seat.powers.brand.platform), id: \.self) { p in
                        SwitchRow(PowerWords.label(p), isOn: Binding(get: { powers.contains(p) }, set: { if $0 { powers.insert(p) } else { powers.remove(p) } }))
                    }
                }
            }
            AdminAct(role == nil ? "Make the role" : "Save", .main, ask: role.map { "This changes \($0.users) \($0.users == 1 ? "person" : "people")." }, done: "Saved") {
                if let role { try await seat.desk.changeRole(role, name: name, powers: powers) } else { try await seat.desk.addRole(key: key, name: name, powers: powers) }
                changed()
            }
            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
        }
        .onAppear { if !ready { ready = true; name = role?.name ?? ""; powers = Set(role?.capabilities ?? []) } }
    }
}

// MARK: - broker

private struct AdminAccountsView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "MT5 accounts") {
            AdminLoad { try await seat.desk.accounts() } content: { list, _ in
                if list.isEmpty { AdminEmpty("No accounts yet. One a member adds in the app shows here.") } else {
                    Card { ForEach(list) { a in
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(String(a.login)) \u{00B7} \(a.server)").textRole(.titleS).figures()
                            Text("\(HubWords.accountKind(a)) \u{00B7} user \(a.userId)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        }
                    } }
                }
            }
        }
    }
}

private struct AdminChannelsView: View {
    var seat: AdminSeat
    var body: some View {
        AdminPage(title: "Channel access") {
            Text("Only people given a channel receive its signals. Give one from the person\u{2019}s page under Users.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            AdminLoad { try await seat.desk.offers() } content: { list, again in
                if list.isEmpty { AdminEmpty("No channels yet. The platform offers channels to \(seat.powers.brand.name), and they show here.") }
                ForEach(list) { ChannelCard(seat: seat, offer: $0, changed: again).id("\($0.id)|\($0.label)|\($0.trailing)") }
            }
        }
    }
}

private struct ChannelCard: View {
    var seat: AdminSeat
    var offer: AdminOffer
    var changed: () -> Void
    @State private var label = ""

    var body: some View {
        Card(offer.title, note: "\(offer.live ? "\u{2713} On" : "\u{2715} Off") \u{00B7} \(offer.symbol)") {
            if seat.can("channels.label") {
                AdminField("Name members see", $label)
                if label != offer.label { AdminAct("Save the name", .main) { try await seat.desk.nameChannel(offer.id, label); changed() } }
            }
            if seat.can("channels.trailing") {
                Text(offer.trailing ? "\u{2713} Members\u{2019} apps may trail stops on its trades." : "\u{2715} Members\u{2019} apps never trail stops on its trades.").textRole(.bodyM)
                AdminAct(offer.trailing ? "Stop trailing for this channel" : "Allow trailing for this channel", ask: "This changes trades from \(offer.title) for every member who gets it.") {
                    try await seat.desk.setTrailing(offer.id, !offer.trailing); changed()
                }
            }
        }
        .onAppear { label = offer.label }
    }
}

private struct AdminProfilesView: View {
    @EnvironmentObject private var hub: HubModel
    var seat: AdminSeat
    @State private var picking = false
    @State private var chosen: NativeProfileImport?
    @State private var problem: String?

    var body: some View {
        AdminPage(title: "Broker profiles") {
            AdminLoad { try await seat.desk.profiles() } content: { list, again in
                Card("Add a profile", note: "The JSON file the desk exports, 64 KB at most. Any login in it is left out.") {
                    WideButton("Choose the file") { problem = nil; picking = true }
                    if let problem { ProblemLine(problem) }
                    if let chosen {
                        let old = list.first { $0.server == chosen.server }
                        Text(chosen.server).textRole(.titleS)
                        Text((chosen.broker.isEmpty ? "No broker name" : chosen.broker) + (old.map { ". It replaces the one from \(DayWords.when($0.updatedMs))." } ?? ". This server is new.")).textRole(.bodyM)
                        AdminAct(old == nil ? "Add it" : "Replace it", .main) { try await seat.desk.addProfile(chosen, replacing: old?.updatedMs); self.chosen = nil; again() }
                    }
                }
                if list.isEmpty { AdminEmpty("No profiles yet.") }
                ForEach(list) { p in
                    Card(p.server, note: "\(p.broker) \u{00B7} changed \(DayWords.when(p.updatedMs)) by user \(p.updatedBy)") {
                        AdminAct("Delete", .danger, ask: "Members on this server may not be able to connect without it.") { try await seat.desk.removeProfile(p); again() }
                    }
                }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.json]) { result in
            do {
                let url = try result.get(), open = url.startAccessingSecurityScopedResource()
                defer { if open { url.stopAccessingSecurityScopedResource() } }
                let file = try FileHandle(forReadingFrom: url)
                defer { try? file.close() }
                chosen = try NativeProfileImport.read(file)
            } catch { chosen = nil; problem = HubWords.problem(error, brand: hub.brandName) }
        }
    }
}
