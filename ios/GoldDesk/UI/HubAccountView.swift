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
                              connection: Binding(get: { hub.connection(for: a) }, set: { hub.setConnection($0, for: a) }),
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

    /// Sets the account up on Connect the way its owner chose for it: Native
    /// MT5 with the profile fetched from the hub, or the MT5 web terminal with
    /// its login and server. A missing native profile is reported, never
    /// turned into a web-terminal login. The password is typed on this phone.
    private func useOnThisPhone(_ a: HubAccount) {
        let kind = hub.connection(for: a)
        guard kind == .native else {
            model.mode = .inApp
            model.brokerKind = BrokerKind.webterm.rawValue
            model.mtLogin = String(a.login)
            model.mtServer = a.server
            notice = "MT5 web terminal set up on Connect for \(String(a.login)) \u{00B7} \(a.server). Enter its MT5 password there; it stays on this phone."
            return
        }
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
                notice = "\(HubWords.problem(error, brand: hub.brandName)) Native MT5 needs this server's connection profile; to connect without one, choose MT5 web terminal for this account."
            }
        }
    }
}

/// One registered MT5 account: its login, server, broker and kind.
struct HubAccountRow: View {
    var account: HubAccount
    var brand: String
    /// How this account connects when used on this phone.
    @Binding var connection: BrokerKind
    var onUse: () -> Void
    var onRemove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Text("\(String(account.login)) \u{00B7} \(account.server)").textRole(.titleM).figures()
            Text(HubWords.accountKind(account))
                .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            Text("On this phone, connect by").textRole(.labelL)
            ChoiceBar(options: [(value: BrokerKind.native, label: BrokerKind.native.label),
                                (value: BrokerKind.webterm, label: BrokerKind.webterm.label)],
                      selection: $connection)
            Text(connection.explanation).textRole(.bodyS).foregroundStyle(Theme.textMuted)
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
                TextField("Server, as MT5 shows it", text: $server).textInputAutocapitalization(.never).autocorrectionDisabled()
                TextField("Broker (optional)", text: $broker)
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
