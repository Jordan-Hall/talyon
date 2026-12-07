import DeskKit
import PhotosUI
import SwiftUI

/// A brand's administration inside the app: only the lists the signed-in
/// role may use (`/v1/me/capabilities`), each row with one action. The hub
/// checks every call again; a refusal is shown in its own words.
struct HubAdminView: View {
    @EnvironmentObject private var hub: HubModel

    var body: some View {
        List {
            if hub.permissions.sections.isEmpty {
                EmptyCard(title: "Nothing to manage",
                          message: "Your role at \(hub.brandName) has no administration. An owner can give you more.")
                    .listRowBackground(Color.clear)
            }
            ForEach(hub.permissions.sections) { section in
                NavigationLink {
                    destination(section)
                } label: {
                    SettingsLinkLabel(title: section.title, summary: summary(section))
                }
            }
        }
        .navigationTitle("Brand administration")
        .task { await hub.refreshAccount() }
    }

    @ViewBuilder private func destination(_ s: HubAdminSection) -> some View {
        switch s {
        case .users: HubUsersView()
        case .accounts: HubAccountsQueueView()
        case .channels: HubChannelsView()
        case .audit: HubAuditView()
        case .branding: HubBrandingView()
        }
    }

    private func summary(_ s: HubAdminSection) -> String {
        switch s {
        case .users: return hub.permissions.changesRoles ? "Who has a login, and their role" : "Who has a login"
        case .accounts: return "The MT5 accounts members have added"
        case .channels: return "Channels offered to \(hub.brandName), and who gets each"
        case .audit: return "Every change, who made it and when"
        case .branding: return "Name, colour, logo and sign-up"
        }
    }
}

/// Loads a list, and says what went wrong in the app's voice.
@MainActor
private func adminLoad<T>(_ hub: HubModel, _ work: (HubClient) async throws -> T) async -> (T?, String?) {
    guard let client = hub.client else { return (nil, "Not signed in.") }
    do {
        return (try await work(client), nil)
    } catch {
        return (nil, HubWords.problem(error, brand: hub.brandName))
    }
}

private struct ProblemText: View {
    var text: String?
    var body: some View {
        if let text {
            HStack(alignment: .top, spacing: Theme.Space.s) {
                ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, Theme.Space.xs)
                Text(text).textRole(.bodyM)
            }
        }
    }
}

private let adminTime: DateFormatter = {
    let f = DateFormatter()
    f.locale = Locale(identifier: "en_GB")
    f.dateFormat = "d MMM HH:mm"
    return f
}()

// MARK: - users

struct HubUsersView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var users: [HubUser] = []
    @State private var query = ""
    @State private var problem: String?

    var body: some View {
        List {
            ProblemText(text: problem)
            ForEach(users) { u in
                NavigationLink {
                    HubUserView(user: u)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(u.name.isEmpty ? u.email : u.name).textRole(.titleM)
                        Text("\(u.email) \u{00B7} \(u.roleName.isEmpty ? u.role : u.roleName)\(u.status == "disabled" ? " \u{00B7} disabled" : "")")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    .frame(minHeight: Theme.minTap, alignment: .leading)
                }
            }
        }
        .searchable(text: $query, prompt: "Email or name")
        .onSubmit(of: .search) { Task { await load() } }
        .navigationTitle("Users")
        .task { await load() }
        .refreshable { await load() }
    }

    private func load() async {
        let (list, p) = await adminLoad(hub) { try await $0.users(query: query) }
        if let list { users = list }
        problem = p
    }
}

/// One user: their role (changed only to a role the hub says you may give)
/// and the channels granted to them.
struct HubUserView: View {
    @EnvironmentObject private var hub: HubModel
    var user: HubUser
    @State private var role: String = ""
    @State private var roles: [HubRole] = []
    @State private var offers: [HubOffer] = []
    @State private var grants: [HubGrant] = []
    @State private var problem: String?
    @State private var notice: String?

    var body: some View {
        List {
            Section {
                KeyValueRow(key: "Email", value: user.email)
                KeyValueRow(key: "Role", value: roles.first { $0.key == role }?.name ?? role)
                ProblemText(text: problem)
                if let notice { Text(notice).textRole(.bodyM) }
            }
            let assignable = hub.permissions.assignable(roles).filter { $0.key != role }
            if !assignable.isEmpty {
                Section {
                    ForEach(assignable) { r in
                        Button("Make \(r.name.isEmpty ? r.key : r.name)") { setRole(r) }
                            .frame(minHeight: Theme.minTap)
                    }
                } header: {
                    Text("Change role")
                } footer: {
                    Text("Only roles no higher than yours are offered. It takes effect on their next request.")
                }
            }
            if hub.permissions.grantsChannels && !offers.isEmpty {
                Section {
                    ForEach(offers) { o in
                        let grant = grants.first { $0.channelId == o.channelId }
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(o.name).textRole(.titleM)
                                Text(grantWords(grant, access: o.access)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer()
                            Button(grant?.allow == true ? "Take away" : "Grant") { setGrant(o, allow: grant?.allow != true) }
                                .buttonStyle(.bordered)
                                .frame(minHeight: Theme.minTap)
                        }
                    }
                } header: {
                    Text("Channel access")
                }
            }
        }
        .navigationTitle(user.name.isEmpty ? user.email : user.name)
        .task { await load() }
    }

    private func grantWords(_ g: HubGrant?, access: String) -> String {
        switch g?.allow {
        case true?: return "\u{2713} Granted"
        case false?: return "\u{2715} Denied"
        default: return "\u{25CB} Not granted"
        }
    }

    private func load() async {
        role = user.role
        var problems: [String] = []
        if hub.permissions.changesRoles {
            let (r, p) = await adminLoad(hub) { try await $0.roles() }
            roles = r ?? []
            if let p { problems.append(p) }
        }
        if hub.permissions.grantsChannels {
            let (o, p1) = await adminLoad(hub) { try await $0.adminChannels() }
            offers = o ?? []
            let (g, p2) = await adminLoad(hub) { try await $0.grants(user: user.id) }
            grants = g ?? []
            problems += [p1, p2].compactMap { $0 }
        }
        problem = problems.first
    }

    private func setRole(_ r: HubRole) {
        Task {
            let (done, p) = await adminLoad(hub) { try await $0.setRole(user: user.id, role: r.key) }
            problem = p
            if done != nil {
                role = r.key
                notice = "\(user.email) is now \(r.name)"
            }
        }
    }

    private func setGrant(_ o: HubOffer, allow: Bool) {
        Task {
            let (done, p) = await adminLoad(hub) { (client: HubClient) async throws -> Void in
                if allow { try await client.setGrant(user: user.id, channel: o.channelId, allow: true) }
                else { try await client.removeGrant(user: user.id, channel: o.channelId) }
            }
            problem = p
            if done != nil {
                let (g, _) = await adminLoad(hub) { try await $0.grants(user: user.id) }
                grants = g ?? grants
            }
        }
    }
}

// MARK: - MT5 accounts

struct HubAccountsQueueView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var accounts: [HubAccount] = []
    @State private var problem: String?

    var body: some View {
        List {
            ProblemText(text: problem)
            if accounts.isEmpty && problem == nil {
                Text("No accounts yet. An account a customer adds in the app shows here.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            ForEach(accounts) { row($0) }
        }
        .navigationTitle("MT5 accounts")
        .task { await load() }
        .refreshable { await load() }
    }

    private func row(_ a: HubAccount) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text("\(String(a.login)) \u{00B7} \(a.server)").textRole(.titleM).figures()
            Text(HubWords.accountKind(a)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        .padding(.vertical, Theme.Space.xs)
    }

    private func load() async {
        let (list, p) = await adminLoad(hub) { try await $0.adminAccounts() }
        if let list { accounts = list }
        problem = p
    }
}

// MARK: - channels

struct HubChannelsView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var offers: [HubOffer] = []
    @State private var problem: String?

    var body: some View {
        List {
            ProblemText(text: problem)
            if offers.isEmpty && problem == nil {
                Text("No channels yet. The platform offers channels to \(hub.brandName); they show here when it does.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            ForEach(offers) { o in
                VStack(alignment: .leading, spacing: 2) {
                    Text(o.label.isEmpty ? o.name : o.label).textRole(.titleM)
                    Text("Only customers you grant it to" + (o.live ? "" : " \u{00B7} switched off"))
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                .frame(minHeight: Theme.minTap, alignment: .leading)
            }
        }
        .navigationTitle("Channel access")
        .task {
            let (list, p) = await adminLoad(hub) { try await $0.adminChannels() }
            offers = list ?? []
            problem = p
        }
    }
}

// MARK: - audit

struct HubAuditView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var rows: [HubAuditRow] = []
    @State private var problem: String?

    var body: some View {
        List {
            ProblemText(text: problem)
            ForEach(rows) { r in
                VStack(alignment: .leading, spacing: 2) {
                    Text(r.action.replacingOccurrences(of: "_", with: " ").replacingOccurrences(of: ".", with: " ")).textRole(.titleS)
                    Text("\(r.target) \u{00B7} \(adminTime.string(from: Date(timeIntervalSince1970: TimeInterval(r.atMs) / 1000)))\(r.actor.map { " \u{00B7} by user \($0)" } ?? "")")
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            }
        }
        .navigationTitle("Audit log")
        .task {
            let (list, p) = await adminLoad(hub) { try await $0.audit() }
            rows = list ?? []
            problem = p
        }
    }
}

// MARK: - branding

struct HubBrandingView: View {
    @EnvironmentObject private var hub: HubModel
    @State private var name = ""
    @State private var accent = ""
    @State private var signUp = "closed"
    @State private var logoItem: PhotosPickerItem?
    @State private var problem: String?
    @State private var notice: String?

    var body: some View {
        Form {
            Section {
                TextField("Brand name", text: $name)
                TextField("Accent, as #rrggbb", text: $accent).textInputAutocapitalization(.never).autocorrectionDisabled()
                ChoiceBar(options: [(value: "open", label: "Anyone can sign up"), (value: "closed", label: "Staff make logins")], selection: $signUp)
                    .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
                Button {
                    save()
                } label: {
                    Text("Save branding").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(Theme.onAccent)
            } footer: {
                Text("The accent colours the sign-in page on the hub. The app itself keeps the colours it was built with, which pass the design's contrast checks.")
            }
            Section {
                PhotosPicker(selection: $logoItem, matching: .images) {
                    Text("Choose a logo").frame(minHeight: Theme.minTap)
                }
            } footer: {
                Text("PNG or JPEG, 256 KB or less.")
            }
            Section {
                ProblemText(text: problem)
                if let notice { Text(notice).textRole(.bodyM) }
            }
        }
        .navigationTitle("Branding")
        .onAppear {
            name = hub.hubBrand?.name ?? ""
            accent = hub.hubBrand?.accent ?? ""
            signUp = hub.hubBrand?.registration ?? "closed"
        }
        .onChange(of: logoItem) { _, item in
            guard let item else { return }
            Task { await upload(item) }
        }
    }

    private func save() {
        Task {
            let (done, p) = await adminLoad(hub) { try await $0.updateBranding(name: name, accent: accent, registration: signUp) }
            problem = p
            if done != nil {
                notice = "Saved"
                await hub.loadBrand()
            }
        }
    }

    private func upload(_ item: PhotosPickerItem) async {
        guard let data = try? await item.loadTransferable(type: Data.self) else {
            problem = "That image could not be read."
            return
        }
        // The hub checks the bytes; send the type they really are.
        let type = data.starts(with: [0x89, 0x50, 0x4E, 0x47]) ? "image/png" : data.starts(with: [0xFF, 0xD8, 0xFF]) ? "image/jpeg" : ""
        guard !type.isEmpty else {
            problem = "The logo must be a PNG or JPEG image."
            return
        }
        let (done, p) = await adminLoad(hub) { try await $0.putLogo(data, contentType: type) }
        problem = p
        if done != nil {
            notice = "Logo saved"
            await hub.loadBrand()
        }
    }
}
