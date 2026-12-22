import SwiftUI

/// Sign in, find the broker, pick its server, log in.
struct AccountsView: View {
    @ObservedObject var core: DeskCoreService
    @Environment(\.dismiss) private var dismiss

    private enum Page: Equatable {
        case home
        case find
        /// `id` is empty for an account that is not on this Mac yet.
        case login(id: String, login: Int64, server: String, broker: String)
        case server
    }

    @State private var page = Page.home
    @State private var busy = false
    @State private var error = ""
    @State private var notice = ""

    @State private var email = ""
    @State private var password = ""
    @State private var method = ""
    @State private var code = ""
    @State private var serverURL = "https://"
    @State private var tenant = ""

    @State private var query = ""
    @State private var found: BrokerSearch?

    @State private var number = ""
    @State private var mtPassword = ""
    @State private var nickname = ""
    @State private var removing: AccountsState.Saved?

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                if page != .home {
                    Button("Back") { go(.home) }
                }
                Text("MT5 accounts").font(.headline)
                Spacer()
                if busy { ProgressView().controlSize(.small) }
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding(14)
            Divider()
            Form {
                if !error.isEmpty { Text(error).foregroundStyle(.red) }
                if !notice.isEmpty { Text(notice) }
                if let state = core.accounts {
                    if let note = state.note { Text(note).foregroundStyle(.orange) }
                    if state.needsServer || page == .server {
                        serverForm
                    } else if let methods = state.codeMethods {
                        codeForm(methods)
                    } else {
                        switch page {
                        case .find: findForm
                        case let .login(id, login, server, broker):
                            loginForm(id: id, login: login, server: server, broker: broker)
                        default: home(state)
                        }
                    }
                } else {
                    ProgressView()
                }
            }
            .formStyle(.grouped)
            .disabled(busy)
        }
        .frame(width: 520, height: 600)
        .task { _ = await core.ask("state") }
        .confirmationDialog(
            "Remove this account from this Mac?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            presenting: removing
        ) { account in
            Button("Remove", role: .destructive) { send("remove", ["id": account.id]) }
        } message: { account in
            Text("This deletes the saved connection to \(account.name) and its password from this Mac. The broker account, its positions and its orders are not touched.")
        }
    }

    private func go(_ next: Page) {
        page = next
        error = ""
        notice = ""
        mtPassword = ""
        nickname = ""
        number = ""
        if case let .login(_, login, _, _) = next, login > 0 { number = String(login) }
    }

    /// A failure is shown and what was typed stays.
    private func send(_ op: String, _ fields: [String: Any] = [:], then: @escaping @MainActor () -> Void = {}) {
        busy = true
        error = ""
        notice = ""
        Task {
            let reply = await core.ask(op, fields)
            busy = false
            if reply.ok {
                then()
            } else {
                if reply.state?.ended != nil { page = .home }
                error = reply.error ?? "Something went wrong. Try again."
            }
        }
    }

    // MARK: signing in

    private var serverForm: some View {
        Section {
            TextField("Server address", text: $serverURL)
            TextField("Brand name on that server", text: $tenant)
            Button("Continue") {
                send("set_hub", ["url": serverURL, "tenant": tenant]) { go(.home) }
            }
            .buttonStyle(.borderedProminent)
        } header: {
            Text("Your server")
        } footer: {
            Text("This build has no brand. Enter the Talyon server you sign in to.")
        }
    }

    private func signInForm(_ state: AccountsState) -> some View {
        Section {
            TextField("Email", text: $email).textContentType(.username)
            SecureField("Password", text: $password).textContentType(.password).onSubmit(signIn)
            HStack {
                Button("Sign in", action: signIn).buttonStyle(.borderedProminent)
                if state.ownServer { Button("Use another server") { go(.server) } }
            }
        } header: {
            Text("Sign in to \(state.brand)")
        } footer: {
            Text(state.ended ?? "Your \(state.brand) account tells this Mac how to reach your broker. Your MT5 password stays on this Mac.")
        }
    }

    private func signIn() {
        send("sign_in", ["email": email, "password": password]) { password = "" }
    }

    private func codeForm(_ methods: [String]) -> some View {
        let chosen = methods.contains(method) ? method : (methods.first ?? "")
        return Section("Enter the code for your account") {
            Picker("Code from", selection: Binding(get: { chosen }, set: { method = $0 })) {
                ForEach(methods, id: \.self) { Text(Self.methodName($0)).tag($0) }
            }
            TextField("Code", text: $code).textContentType(.oneTimeCode).onSubmit { answer(chosen) }
            HStack {
                Button("Continue") { answer(chosen) }.buttonStyle(.borderedProminent)
                if chosen == "email" {
                    Button("Email me a code") {
                        send("email_code") { notice = "Code sent. Check your email." }
                    }
                }
                Button("Cancel") { send("cancel_code") }
            }
        }
    }

    private func answer(_ method: String) {
        send("answer", ["method": method, "code": code]) {
            code = ""
            password = ""
        }
    }

    private static func methodName(_ method: String) -> String {
        switch method {
        case "totp": "Authenticator app"
        case "email": "Email code"
        case "recovery": "Recovery code"
        default: method
        }
    }

    // MARK: accounts

    @ViewBuilder
    private func home(_ state: AccountsState) -> some View {
        if !state.accounts.isEmpty {
            Section {
                ForEach(state.accounts) { account in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(account.active ? "\(account.name) (in use)" : account.name)
                            Text(account.detail).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Log in") {
                            go(.login(id: account.id, login: account.login, server: account.server, broker: ""))
                        }
                        Button("Remove", role: .destructive) { removing = account }
                    }
                }
            } header: {
                Text("On this Mac")
            } footer: {
                Text("View only: this Mac shows the account and cannot trade it.")
            }
        }
        if let member = state.member {
            if !state.registered.isEmpty {
                Section("Your other accounts") {
                    ForEach(state.registered) { account in
                        HStack {
                            Text(account.detail)
                            Spacer()
                            Button("Log in") {
                                go(.login(id: "", login: account.login, server: account.server, broker: account.broker))
                            }
                        }
                    }
                }
            }
            Section {
                Button("Add an MT5 account") {
                    query = ""
                    found = nil
                    go(.find)
                }
                .buttonStyle(.borderedProminent)
            }
            Section("Signed in") {
                HStack {
                    Text(member.email)
                    Spacer()
                    Button("Sign out") { send("sign_out") }
                }
            }
        } else {
            signInForm(state)
        }
        if state.connected {
            Section {
                Button("Disconnect from the account in use") { send("disconnect") }
            }
        }
    }

    private var findForm: some View {
        Group {
            Section("Find your broker") {
                TextField("Broker or server name", text: $query)
            }
            Section {
                if let found {
                    if query.trimmingCharacters(in: .whitespaces).isEmpty {
                        ForEach(found.suggested) { broker in
                            Button(broker.name) { query = broker.query }
                        }
                    } else if found.servers.isEmpty {
                        Text("No server found. Type the name as MetaTrader shows it, or your broker's company name.")
                    } else {
                        ForEach(found.servers) { server in
                            HStack {
                                VStack(alignment: .leading) {
                                    Text(server.name)
                                    Text("\(server.company) · \(server.kind)").font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Button("Choose") {
                                    go(.login(id: "", login: 0, server: server.name, broker: server.company))
                                }
                                .disabled(!server.reachable)
                            }
                        }
                        if found.truncated { Text("More servers match. Type more of the name.") }
                    }
                } else {
                    ProgressView()
                }
            }
        }
        // A new letter cancels the search before it.
        .task(id: query) {
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(350)) }
            if Task.isCancelled { return }
            let reply = await core.ask("search", ["q": query], as: BrokerSearch.self)
            if Task.isCancelled { return }
            error = reply.error ?? ""
            found = reply.result ?? BrokerSearch(servers: [], suggested: [], truncated: false)
        }
    }

    private func loginForm(id: String, login: Int64, server: String, broker: String) -> some View {
        Section {
            TextField("MT5 account number", text: $number).disabled(login > 0)
            SecureField(id.isEmpty ? "MT5 password" : "MT5 password (blank: the saved one)", text: $mtPassword)
                .onSubmit { connect(id: id, server: server, broker: broker) }
            if id.isEmpty { TextField("Name for this account (optional)", text: $nickname) }
            Button("Connect") { connect(id: id, server: server, broker: broker) }
                .buttonStyle(.borderedProminent)
        } header: {
            Text(server)
        } footer: {
            Text("The password goes to your broker and to this Mac's Keychain, nowhere else. This Mac shows the account and cannot trade it.")
        }
    }

    private func connect(id: String, server: String, broker: String) {
        // The main window then shows the broker's own answer.
        if !id.isEmpty {
            send("log_in", ["id": id, "password": mtPassword]) { dismiss() }
            return
        }
        guard let login = Int64(number.trimmingCharacters(in: .whitespaces)) else {
            error = "Enter your MT5 account number."
            return
        }
        send("connect", ["login": login, "server": server, "broker": broker, "password": mtPassword, "name": nickname]) {
            dismiss()
        }
    }
}
