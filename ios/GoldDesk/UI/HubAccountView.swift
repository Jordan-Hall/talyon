import DeskKit
import SwiftUI

/// The brand account on gd-hub: sign in or create an account, the MT5
/// accounts registered with the brand, and the
/// way into brand administration for staff. The server address sits one
/// level down; with none set this page only offers it.
struct HubAccountView: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var model: AppModel
    @State private var signingUp = false
    @State private var name = ""
    @State private var email = ""
    @State private var password = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var notice: String?
    @State private var removing: HubAccount?
    @State private var confirmSignOut = false
    @State private var code = ""
    @State private var method = "totp"

    var body: some View {
        List {
            if !hub.enabled {
                Section {
                    Text("Sign in to \(hub.brand.name) to receive its signals on this phone and register your MT5 accounts with it.")
                        .textRole(.bodyM)
                } footer: {
                    Text("Without a server address the app works with your own desk only, as before.")
                }
                HubAddressSection()
            } else {
                header
                if hub.signedIn { signedInSections } else if hub.challenge != nil { secondStepSection } else { signInSection }
                Section {
                    NavigationLink {
                        List { HubAddressSection() }.navigationTitle("Server address")
                    } label: {
                        SettingsLinkLabel(title: "Server address", summary: hub.address)
                    }
                }
            }
        }
        .navigationTitle("\(hub.brandName) account")
        .task { if hub.enabled && hub.hubBrand == nil { await hub.loadBrand() } }
        .refreshable { await hub.refreshAccount() }
        .confirmationDialog("Remove this account?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { a in
            Button("Remove \(String(a.login)) from \(hub.brandName)", role: .destructive) { remove(a) }
            Button("Keep it as it is", role: .cancel) {}
        } message: { _ in
            Text("\(hub.brandName) stops counting it for your signals. The MT5 account itself, its positions and orders are not touched.")
        }
        .confirmationDialog("Sign out of \(hub.brandName)?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { Task { await hub.signOut() } }
            Button("Stay signed in", role: .cancel) {}
        } message: {
            Text("Signals from \(hub.brandName) stop reaching this phone until you sign in again. Your desk connection is not affected.")
        }
    }

    // MARK: - parts

    private var header: some View {
        Section {
            HStack(spacing: Theme.Space.m) {
                if let logo = hub.logo {
                    Image(uiImage: logo).resizable().scaledToFit().frame(width: 48, height: 48)
                        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.control))
                }
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text(hub.brandName).textRole(.headline)
                    if hub.signedIn {
                        Text(hub.roleName.isEmpty ? hub.email : "\(hub.email) \u{00B7} \(hub.roleName)")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        Text("Signals: \(hub.streamLine)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                }
            }
            .listRowBackground(Color.clear)
            if let error = hub.lastError {
                HStack(alignment: .top, spacing: Theme.Space.s) {
                    ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, Theme.Space.xs)
                    Text(error).textRole(.bodyM)
                }
            }
        }
    }

    @ViewBuilder private var signInSection: some View {
        let open = hub.hubBrand?.signUpOpen == true
        Section {
            if open {
                ChoiceBar(options: [(value: false, label: "Sign in"), (value: true, label: "Create account")], selection: $signingUp)
                    .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
            }
            if signingUp && open {
                TextField("Your name", text: $name).textContentType(.name)
            }
            TextField("Email", text: $email)
                .keyboardType(.emailAddress).textContentType(.username)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
            SecureField("Password", text: $password).textContentType(signingUp ? .newPassword : .password)
            Button {
                submit(create: signingUp && open)
            } label: {
                Text(busy ? (signingUp ? "Creating…" : "Signing in…") : (signingUp && open ? "Create account" : "Sign in"))
                    .textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
            }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(Theme.onAccent)
            .disabled(busy || email.isEmpty || password.isEmpty)
            if let problem {
                Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution)
            }
            if !signingUp {
                NavigationLink("Forgot password?") { HubForgotPasswordView(email: email) }
            }
        } footer: {
            Text(open ? "This is your \(hub.brandName) login, not your MT5 password."
                      : "\(hub.brandName) hands out logins. Ask its staff for one; this is not your MT5 password.")
        }
    }

    /// The code after the password: from the authenticator app, by email, or a recovery code.
    @ViewBuilder private var secondStepSection: some View {
        let methods = hub.challenge?.methods ?? []
        let current = methods.contains(method) ? method : (methods.first { $0 != "recovery" } ?? "recovery")
        Section {
            Text(current == "totp" ? "Enter the 6-digit code from your authenticator app."
                 : current == "email" ? "Enter the 6-digit code we emailed you."
                 : "Enter one of your recovery codes. Each works once.")
                .textRole(.bodyM)
            TextField(current == "recovery" ? "Recovery code" : "Code", text: $code)
                .keyboardType(current == "recovery" ? .asciiCapable : .numberPad)
                .textContentType(.oneTimeCode).textInputAutocapitalization(.never).autocorrectionDisabled()
            Button {
                busy = true
                Task {
                    problem = await hub.answer(method: current, code: code)
                    busy = false
                    if problem == nil { code = "" }
                }
            } label: {
                Text(busy ? "One moment…" : "Confirm").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
            }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(Theme.onAccent)
            .disabled(busy || code.isEmpty)
            ForEach(methods.filter { $0 != current }, id: \.self) { m in
                Button(m == "totp" ? "Use my authenticator app" : m == "email" ? "Email me a code instead" : "Use a recovery code") {
                    method = m; code = ""
                    if m == "email" { Task { problem = await hub.emailSignInCode() } }
                }
                .frame(minHeight: Theme.minTap)
            }
            if let problem {
                Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution)
            }
            Button("Back to sign in") { hub.cancelChallenge(); code = ""; problem = nil }
                .frame(minHeight: Theme.minTap)
        } header: {
            Text("Confirm it's you")
        }
    }

    @ViewBuilder private var signedInSections: some View {
        Section {
            if hub.accounts.isEmpty {
                EmptyCard(title: "No MT5 accounts yet",
                          message: "Add the MT5 account you trade with \(hub.brandName). Its signals start once \(hub.brandName) verifies it.")
                    .listRowBackground(Color.clear)
            }
            ForEach(hub.accounts) { a in
                HubAccountRow(account: a, brand: hub.brandName,
                              onUse: { useOnThisPhone(a) }, onRemove: { removing = a })
            }
            NavigationLink {
                HubAddAccountView()
            } label: {
                SettingsLinkLabel(title: "Add an MT5 account", summary: "Login, server and broker. The password stays on this phone.")
            }
            if let notice {
                Text(notice).textRole(.bodyM)
            }
        } header: {
            Text("MT5 accounts")
        }
        Section {
            NavigationLink {
                HubSignalsPage()
            } label: {
                SettingsLinkLabel(title: "Signals from \(hub.brandName)",
                                  summary: hub.feed.items.first.map { HubWords.signal($0).head } ?? "None yet")
            }
        }
        if hub.permissions.hasAdmin {
            Section {
                NavigationLink {
                    HubAdminView()
                } label: {
                    SettingsLinkLabel(title: "Brand administration",
                                      summary: hub.permissions.sections.map(\.title).joined(separator: ", "))
                }
            }
        }
        Section {
            Button("Sign out…", role: .destructive) { confirmSignOut = true }
                .frame(minHeight: Theme.minTap)
        }
    }

    // MARK: - actions

    private func submit(create: Bool) {
        busy = true
        problem = nil
        Task {
            let result = await create
                ? hub.register(name: name, email: email, password: password)
                : hub.signIn(email: email, password: password)
            busy = false
            problem = result
            if result == nil { password = "" }
        }
    }

    private func remove(_ a: HubAccount) {
        Task {
            if let p = await hub.removeAccount(a) { notice = p } else { notice = "Removed \(String(a.login))" }
        }
    }

    /// Sets the account up on Connect with the native profile fetched from the
    /// hub. The password is typed on this phone.
    private func useOnThisPhone(_ a: HubAccount) {
        Task {
            do {
                let bundle = try await hub.nativeBundle(for: a)
                model.nativeBundle = bundle
                model.mode = .inApp
                model.brokerKind = BrokerKind.native.rawValue
                model.mtLogin = String(bundle.login)
                model.mtServer = bundle.server
                notice = "Native MT5 set up on Connect for \(String(a.login)) \u{00B7} \(a.server). Enter its MT5 password there; it stays on this phone."
            } catch {
                notice = "\(HubWords.problem(error, brand: hub.brandName))"
            }
        }
    }
}

/// One registered MT5 account: its login, server, broker and kind.
struct HubAccountRow: View {
    var account: HubAccount
    var brand: String
    var onUse: () -> Void
    var onRemove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Text("\(String(account.login)) \u{00B7} \(account.server)").textRole(.titleM).figures()
            Text(HubWords.accountKind(account))
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            HStack(spacing: Theme.Space.s) {
                Button(action: onUse) {
                    Text("Use on this phone").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.bordered)
                Button(role: .destructive, action: onRemove) {
                    Text("Remove…").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.bordered)
            }
        }
        .padding(.vertical, Theme.Space.xs)
    }
}

/// Register an MT5 account: login, server, broker and account type. There is
/// no password field, by design.
struct HubAddAccountView: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    @State private var login = ""
    @State private var server = ""
    @State private var broker = ""
    @State private var mode = "real"
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        Form {
            Section {
                TextField("MT5 login", text: $login).keyboardType(.numberPad)
                NavigationLink {
                    Mt5ServerPicker { name, company, kind in
                        server = name
                        broker = company
                        mode = kind
                    }
                } label: {
                    SettingsLinkLabel(title: server.isEmpty ? "Choose your broker and server" : server,
                                      summary: server.isEmpty ? "Search by broker or server name" : broker.isEmpty ? "Typed by you" : broker)
                }
                ChoiceBar(options: [(value: "real", label: "Real money"), (value: "demo", label: "Demo")], selection: $mode)
                    .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
            } footer: {
                Text("Your MT5 password is never sent to \(hub.brandName). It stays on this phone, for this phone's own connection to the broker.")
            }
            Section {
                Button {
                    busy = true
                    problem = nil
                    Task {
                        problem = await hub.addAccount(login: login, server: server, broker: broker, mode: mode)
                        busy = false
                        if problem == nil { dismiss() }
                    }
                } label: {
                    Text(busy ? "Adding…" : "Add account").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(Theme.onAccent)
                .disabled(busy || login.isEmpty || server.isEmpty)
                if let problem { Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution) }
            }
        }
        .navigationTitle("Add an MT5 account")
    }
}

/// Pick a broker, then one of its servers: one wrong character in a server
/// name reads as a wrong password, so it is typed only when the list lacks it.
/// `onPick` gets the server's name, the broker's company ("" when typed) and
/// "demo" or "real".
struct Mt5ServerPicker: View {
    var onPick: (_ server: String, _ company: String, _ mode: String) -> Void

    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    @State private var typed = ""
    /// A suggested broker's own search, until something else is typed.
    @State private var chosen: HubSuggestedBroker?
    @State private var suggested: [HubSuggestedBroker] = []
    @State private var found: HubMt5Search?
    @State private var problem: String?
    @State private var attempt = 0

    init(onPick: @escaping (_ server: String, _ company: String, _ mode: String) -> Void) {
        self.onPick = onPick
    }

    private var name: String { typed.trimmingCharacters(in: .whitespaces) }
    private var query: String {
        if let chosen, chosen.name == typed { return chosen.query }
        return name
    }

    var body: some View {
        List {
            Section {
                TextField("For example IC Markets or FTMO-Server3", text: $typed)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                if let problem {
                    Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution)
                    Button("Try again") { attempt += 1 }.frame(minHeight: Theme.minTap)
                } else if let line = statusLine {
                    Text(line).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            } header: {
                Text("Broker or server")
            }
            if query.isEmpty {
                if !suggested.isEmpty {
                    Section("Popular brokers") {
                        ForEach(suggested, id: \.name) { b in
                            Button(b.name) {
                                chosen = b
                                typed = b.name
                            }
                            .frame(minHeight: Theme.minTap)
                        }
                    }
                }
            } else if let found {
                ForEach(found.brokers, id: \.company) { broker in
                    Section(broker.company) {
                        ForEach(broker.servers) { s in serverRow(s) }
                    }
                }
            }
            if name.count >= 3 && (problem != nil || found?.lists(name) == false) {
                Section {
                    Button("Use \u{201C}\(name)\u{201D} as the server name") {
                        let practice = ["demo", "trial", "contest"].contains { name.lowercased().contains($0) }
                        pick(name, "", practice ? "demo" : "real")
                    }
                    .frame(minHeight: Theme.minTap)
                }
            }
        }
        .navigationTitle("Your broker")
        // Runs again, and drops the search under way, whenever what to ask for changes.
        .task(id: "\(attempt) \(query)") { await look() }
    }

    private var statusLine: String? {
        guard query.count > 1 else { return nil }
        guard let found else { return "Looking up servers\u{2026}" }
        if found.brokers.isEmpty {
            // Two letters find only a broker whose whole name that is, like XM.
            return query.count < 3 ? "Type at least 3 letters."
                : "No broker by that name. Check the spelling, or use the server name shown in MT5."
        }
        return found.truncated ? "Showing the closest matches. Type more of the name to narrow it." : nil
    }

    private func serverRow(_ s: HubMt5Server) -> some View {
        Button {
            pick(s.name, s.company, s.mode)
        } label: {
            HStack {
                Text(s.name).textRole(.bodyM)
                Spacer()
                Text(!s.reachable ? "Not reachable" : s.mode == "demo" ? "Demo" : "Real money")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .frame(minHeight: Theme.minTap)
        }
        .disabled(!s.reachable)
    }

    private func pick(_ server: String, _ company: String, _ mode: String) {
        onPick(server, company, mode)
        dismiss()
    }

    private func look() async {
        found = nil
        problem = nil
        let asked = query
        if asked.count == 1 { return }
        do {
            // A pause in typing, so not every letter is a search.
            if !asked.isEmpty { try await Task.sleep(nanoseconds: 280_000_000) }
            let answer = try await hub.searchMt5Servers(asked)
            if Task.isCancelled { return }
            if asked.isEmpty { suggested = answer.suggested } else { found = answer }
        } catch {
            if Task.isCancelled { return }
            problem = HubWords.problem(error, brand: hub.brandName)
        }
    }
}

/// Where the brand's gd-hub is. Empty turns every hub screen off.
struct HubAddressSection: View {
    @EnvironmentObject private var hub: HubModel
    @State private var text = ""
    @State private var problem: String?
    @State private var saved = false

    var body: some View {
        Section {
            TextField("https://hub.example.com", text: $text)
                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
            Button {
                problem = hub.setAddress(text)
                saved = problem == nil
            } label: {
                Text(saved ? "Saved" : "Save address").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
            }
            if let problem { Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution) }
        } header: {
            Text("Server address")
        } footer: {
            Text("\(hub.brand.name) gives you this address. Changing it signs you out here. Leave it empty to use the app with your own desk only.")
        }
        .onAppear { text = hub.address }
        .onChange(of: text) { _, _ in saved = false }
    }
}

/// A settings link (docs/DESIGN.md): a title and what it does now, one line.
struct SettingsLinkLabel: View {
    var title: String
    var summary: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).textRole(.titleM)
            Text(summary.isEmpty ? "Not set" : summary).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(2)
        }
        .frame(minHeight: Theme.minTap, alignment: .leading)
    }
}
