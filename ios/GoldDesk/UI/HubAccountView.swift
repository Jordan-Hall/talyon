import DeskKit
import SwiftUI

/// The brand sign-in: in, out, the second step, the password and the server.
struct ProfileView: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var signingUp = false
    @State private var name = ""
    @State private var email = ""
    @State private var password = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var confirmSignOut = false
    @State private var code = ""
    @State private var method = "totp"

    var body: some View {
        SettingsPage(page: .profile) {
            if hub.enabled {
                signIn.setting("profile.signin")
                if hub.signedIn { SecurityCards() } else {
                    Card("Password", note: "Forgotten it? We email you a code to choose a new one.") {
                        NavigationLink { HubForgotPasswordView(email: email) } label: {
                            Text("Forgot password").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14)
                        }
                        .buttonStyle(.bordered)
                    }
                    .setting("profile.password")
                }
            } else {
                Text("Sign in to \(hub.brand.name) for paper accounts, its signals, and the list of brokers. It needs the server\u{2019}s address first.").textRole(.bodyM)
            }
            HubAddressSection().setting("profile.address")
        }
        .task { if hub.enabled && hub.hubBrand == nil { await hub.loadBrand() } }
        .refreshable { await hub.refreshAccount() }
        .confirmationDialog("Sign out of \(hub.brandName)?", isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { Task { await hub.signOut() } }
            Button("Stay signed in", role: .cancel) {}
        } message: {
            Text("Signals and paper accounts from \(hub.brandName) stop here until you sign in again. A connected MT5 account is not affected.")
        }
    }

    @ViewBuilder private var signIn: some View {
        Card {
            HStack(spacing: Theme.Space.m) {
                if let logo = hub.logo {
                    Image(platform: logo).resizable().scaledToFit().frame(width: 48, height: 48)
                        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.control))
                        .accessibilityHidden(true)
                }
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Heading(hub.brandName)
                    if hub.signedIn {
                        Text(hub.roleName.isEmpty ? hub.email : "\(hub.email) \u{00B7} \(hub.roleName)").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                        Text("Signals: \(hub.streamLine)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                }
            }
            if let error = hub.lastError { ProblemLine(error) }
            if hub.signedIn { signedIn } else if hub.challenge != nil { secondStep } else { form }
        }
    }

    @ViewBuilder private var signedIn: some View {
        WideButton("Accounts") { router.open(.accounts) }
        if hub.permissions.hasAdmin { WideButton("Brand admin") { router.open(.admin) } }
        WideButton("Sign out\u{2026}", .danger) { confirmSignOut = true }
    }

    @ViewBuilder private var form: some View {
        let open = hub.hubBrand?.signUpOpen == true
        if open {
            ChoiceBar(options: [(value: false, label: "Sign in"), (value: true, label: "Create account")], selection: $signingUp)
        }
        if signingUp && open { TextField("Your name", text: $name).holds(.name).fieldBox() }
        TextField("Email", text: $email)
            .keys(.email).holds(.username).asTyped().autocorrectionDisabled().fieldBox()
        SecureField("Password", text: $password).holds(signingUp ? .newPassword : .password).fieldBox()
        WideButton(busy ? "One moment\u{2026}" : signingUp && open ? "Create account" : "Sign in", .main) { submit(create: signingUp && open) }
            .disabled(busy || email.isEmpty || password.isEmpty)
        if let problem { ProblemLine(problem) }
        Text(open ? "This is your \(hub.brandName) login, not your MT5 password."
                  : "\(hub.brandName) hands out logins. Ask its staff for one; this is not your MT5 password.")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
    }

    /// The code after the password: from the authenticator app, by email, or a recovery code.
    @ViewBuilder private var secondStep: some View {
        let methods = hub.challenge?.methods ?? []
        let current = methods.contains(method) ? method : (methods.first { $0 != "recovery" } ?? "recovery")
        Text("Confirm it\u{2019}s you").textRole(.titleS)
        Text(current == "totp" ? "Enter the 6-digit code from your authenticator app."
             : current == "email" ? "Enter the 6-digit code we emailed you."
             : "Enter one of your recovery codes. Each works once.").textRole(.bodyM)
        TextField(current == "recovery" ? "Recovery code" : "Code", text: $code)
            .keys(current == "recovery" ? .letters : .whole)
            .holds(.code).asTyped().autocorrectionDisabled().fieldBox()
        WideButton(busy ? "One moment\u{2026}" : "Confirm", .main) {
            busy = true
            Task {
                problem = await hub.answer(method: current, code: code)
                busy = false
                if problem == nil { code = "" }
            }
        }
        .disabled(busy || code.isEmpty)
        ForEach(methods.filter { $0 != current }, id: \.self) { m in
            WideButton(m == "totp" ? "Use my authenticator app" : m == "email" ? "Email me a code instead" : "Use a recovery code") {
                method = m; code = ""
                if m == "email" { Task { problem = await hub.emailSignInCode() } }
            }
        }
        if let problem { ProblemLine(problem) }
        WideButton("Back to sign in") { hub.cancelChallenge(); code = ""; problem = nil }
    }

    private func submit(create: Bool) {
        busy = true
        problem = nil
        Task {
            let result: String?
            if create { result = await hub.register(name: name, email: email, password: password) }
            else { result = await hub.signIn(email: email, password: password) }
            busy = false
            problem = result
            if result == nil { password = "" }
        }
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
                    .asTyped().autocorrectionDisabled()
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

/// Where the brand's server is. Without one, only MT5 on a paired computer works.
struct HubAddressSection: View {
    @EnvironmentObject private var hub: HubModel
    @State private var text = ""
    @State private var problem: String?
    @State private var saved = false
    @State private var confirm = false

    var body: some View {
        Card("Brand server", note: "\(hub.brand.name) gives you this address. Changing it signs you out here.") {
            TextField("https://hub.example.com", text: $text)
                .keys(.address).asTyped().autocorrectionDisabled().fieldBox()
            WideButton(saved ? "Saved" : "Save address") { if hub.signedIn { confirm = true } else { save() } }
                .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines) == hub.address)
            if let problem { ProblemLine(problem) }
        }
        .onAppear { text = hub.address }
        .onChange(of: text) { _, _ in saved = false }
        .confirmationDialog("Change the server address?", isPresented: $confirm, titleVisibility: .visible) {
            Button("Change it and sign out", role: .destructive) { save() }
            Button("Keep it", role: .cancel) { text = hub.address }
        }
    }

    private func save() {
        problem = hub.setAddress(text)
        saved = problem == nil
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
