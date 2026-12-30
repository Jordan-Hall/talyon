import DeskKit
import SwiftUI

/// Every account, MT5 and paper, in one list: which one is in use, whether it
/// may trade on its own, and adding another.
struct AccountsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var adding = false
    @State private var mt5: Mt5Form?
    @State private var paperForm = false
    @State private var arming = false
    @State private var removing: AccountLine?
    @State private var note: String?
    @State private var problem: String?
    @State private var busy = false
    @State private var renaming: PaperAccount?
    @State private var newName = ""
    @State private var resetting: PaperAccount?

    /// What the MT5 form starts with.
    struct Mt5Form: Identifiable {
        var login = ""
        var server = ""
        var broker = ""
        var id: String { "\(login)@\(server)" }
    }

    private var lines: [AccountLine] {
        var saved = model.saved
        // The owner's computer trades an account too, and it can be gone back to.
        if model.mode == .desk, let s = model.engineState, s.login > 0 {
            let id = SavedMt5.id(s.login, s.server)
            if !saved.contains(where: { $0.id == id }) { saved.insert(SavedMt5(login: s.login, server: s.server), at: 0) }
        }
        let used = model.account ?? (model.mode == .inApp ? model.current?.key : nil)
        return AccountList.lines(saved: saved, hub: hub.accounts, paper: model.paper, used: used)
    }

    var body: some View {
        SettingsPage(page: .accounts) {
            messages
            list
            WideButton("Add an account", .main) { problem = nil; note = nil; adding = true }.disabled(model.connecting || busy).setting("accounts.add")
            if !model.onPaper { arm }
            ArmedElsewhereCard()
        }
        .refreshable { await reload() }
        .task { await reload() }
        .sheet(isPresented: $adding) { AddAccountSheet(paperCount: model.paper.count) { choice in open(choice) }.sheetRoom() }
        .sheet(item: $mt5) { form in Mt5Sheet(login: form.login, server: form.server, broker: form.broker) { note = $0 }.sheetRoom() }
        .sheet(isPresented: $paperForm) { PaperSheet { note = $0 }.sheetRoom() }
        .sheet(isPresented: $arming) { ArmSheet().presentationDetents([.medium, .large]).sheetRoom(height: 460) }
        .confirmationDialog(removeTitle, isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { line in
            Button("Remove", role: .destructive) { remove(line) }
            Button("Keep it", role: .cancel) {}
        } message: { line in
            Text(line.key.isPaper ? "Its trades, orders and history are deleted. This cannot be undone."
                 : "\(DeviceWords.capital) forgets the account and its password. The account itself, its trades and its orders at the broker are not touched.")
        }
        .confirmationDialog("Start \(resetting?.name ?? "this account") again?", isPresented: Binding(get: { resetting != nil }, set: { if !$0 { resetting = nil } }),
                            titleVisibility: .visible, presenting: resetting) { p in
            Button("Start again", role: .destructive) { run { await model.changePaper { try await $0.resetPaperAccount(String(p.id)) } } }
            Button("Keep it as it is", role: .cancel) {}
        } message: { _ in Text("Its trades and orders are cleared and the balance goes back to where it started.") }
        .alert("New name", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming) { p in
            TextField("Name", text: $newName)
            Button("Save") { run { await model.changePaper { try await $0.renamePaperAccount(String(p.id), name: newName) } } }
            Button("Cancel", role: .cancel) {}
        }
    }

    private var removeTitle: String { "Remove \(removing?.name ?? "this account")?" }

    // MARK: - parts

    @ViewBuilder private var messages: some View {
        if let problem { ProblemLine(problem) }
        if let note { Text(note).textRole(.bodyM).accessibilityAddTraits(.updatesFrequently) }
        if model.connecting {
            HStack(spacing: Theme.Space.s) { ProgressView(); Text("Connecting…").textRole(.bodyM) }
        } else if !model.onPaper, let error = model.lastError, model.hasMt5 {
            Card(model.loginFailure?.title ?? "Not connected", note: error) {
                if model.mode == .inApp, let current = model.current, model.loginFailure == .refused || model.loginFailure == nil {
                    WideButton("Enter the password again", .main) { mt5 = Mt5Form(login: String(current.login), server: current.server) }
                }
                WideButton("Try again") { Task { await model.connect() } }
            }
        }
        if let old = model.needsSignIn {
            Card("Sign in to MT5 \(String(old.login)) once more",
                 note: "The app now connects straight to your broker, so it needs this account\u{2019}s password one more time.") {
                WideButton("Sign in", .main) { mt5 = Mt5Form(login: String(old.login), server: old.server) }
            }
        }
    }

    private var list: some View {
        Card("Your accounts") {
            if lines.isEmpty {
                Text("None yet. Add your MT5 account, or a paper one to practise on.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
            ForEach(lines) { line in row(line) }
            if hub.signedIn, let error = model.paperError { ProblemLine(error) }
            if !hub.signedIn && hub.enabled {
                Text("Sign in to \(hub.brandName) to add accounts and to see your paper ones.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                WideButton("Sign in") { router.open(.profile) }
            }
        }
        .setting("accounts.list")
    }

    private func row(_ line: AccountLine) -> some View {
        HStack(alignment: .center, spacing: Theme.Space.s) {
            VStack(alignment: .leading, spacing: 2) {
                Text(line.inUse ? "\u{2713} \(line.name)" : line.name).textRole(.titleM)
                Text(line.inUse ? "In use \u{00B7} \(line.detail)" : line.detail).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            if !line.inUse {
                Button(line.ready ? "Use" : "Sign in") { use(line) }
                    .buttonStyle(.bordered).frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                    .disabled(busy || model.connecting)
                    .accessibilityLabel("\(line.ready ? "Use" : "Sign in to") \(line.name)")
            }
            Menu {
                if let id = line.key.paperId, let p = model.paper.first(where: { String($0.id) == id }) {
                    Button("Rename…") { newName = p.name; renaming = p }
                    Button("Start again…") { resetting = p }
                }
                Button("Remove…", role: .destructive) { removing = line }
            } label: {
                Image(systemName: "ellipsis").frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle())
            }
            .accessibilityLabel("More for \(line.name)")
            .disabled(busy || (model.mode == .desk && line.inUse))
        }
        .frame(minHeight: Theme.minTap)
    }

    private var arm: some View {
        let engine = model.engineState?.engine
        let armed = engine?.armed == true
        return VStack(alignment: .leading, spacing: Theme.Space.m) {
            ArmedPanel(armed: armed, hint: EngineText.armHint(engine))
            if armed {
                WideButton("Disarm") { Task { await model.disarm() } }
            } else {
                WideButton("Arm…", .main) { arming = true }.disabled(!model.engineConnected || engine?.transportUp != true)
                if model.hasMt5 && model.engineConnected {
                    Text("Placing or changing a trade from this app also needs it armed.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            }
        }
        .setting("accounts.arm")
    }

    // MARK: - actions

    private func reload() async {
        await hub.refreshAccount()
        if hub.signedIn { await model.refreshPaper() }
    }

    private func open(_ choice: AddAccountSheet.Choice) {
        adding = false
        // The next sheet opens once this one has gone.
        Task {
            try? await Task.sleep(nanoseconds: 450_000_000)
            switch choice {
            case .mt5: mt5 = Mt5Form()
            case .paper: paperForm = true
            case .signIn: router.open(.profile)
            }
        }
    }

    private func use(_ line: AccountLine) {
        note = nil; problem = nil
        guard line.ready else {
            if case let .mt5(login, server) = line.key {
                mt5 = Mt5Form(login: String(login), server: server, broker: hub.accounts.first { $0.id == line.hubId }?.broker ?? "")
            }
            return
        }
        busy = true
        Task {
            await model.use(line.key)
            busy = false
            if model.account == line.key || line.key == model.current?.key && model.connected { note = "\(line.name) is in use." }
        }
    }

    private func remove(_ line: AccountLine) {
        if let id = line.key.paperId {
            run { await model.changePaper { try await $0.deletePaperAccount(id) } }
            return
        }
        guard case let .mt5(login, server) = line.key else { return }
        run {
            await model.forget(SavedMt5(login: login, server: server))
            guard let account = hub.accounts.first(where: { $0.id == line.hubId }) else { return nil }
            return await hub.removeAccount(account)
        }
    }

    private func run(_ work: @escaping () async -> String?) {
        busy = true; problem = nil; note = nil
        Task {
            problem = await work()
            busy = false
        }
    }
}

/// MT5 or paper.
struct AddAccountSheet: View {
    enum Choice { case mt5, paper, signIn }
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    var paperCount: Int
    var choose: (Choice) -> Void

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    if !hub.signedIn {
                        Card("Sign in first", note: "\(hub.brandName) holds the list of brokers and your paper accounts. It never sees your MT5 password.") {
                            WideButton("Sign in to \(hub.brandName)", .main) { choose(.signIn) }
                        }
                    } else {
                        Card("MT5 account", note: "Demo or real. Find your broker, then sign in.") {
                            WideButton("Add an MT5 account", .main) { choose(.mt5) }
                        }
                        Card("New paper account", note: "Pretend money at live prices. Nothing reaches a broker.") {
                            if paperCount >= PaperAccount.most {
                                Text("Ten paper accounts is the most. Remove one first.").textRole(.bodyM)
                            } else {
                                WideButton("Make a paper account", .main) { choose(.paper) }
                            }
                        }
                    }
                }
                .padding(Theme.Space.l)
            }
            .background(Theme.background)
            .navigationTitle("Add an account")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}

/// Broker and server, number, password.
struct Mt5Sheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State var login: String
    @State var server: String
    @State var broker: String
    var done: (String) -> Void
    @State private var password = ""
    @State private var failure: LoginFailure?
    @State private var busy = false

    init(login: String, server: String, broker: String, done: @escaping (String) -> Void) {
        _login = State(initialValue: login); _server = State(initialValue: server); _broker = State(initialValue: broker)
        self.done = done
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    NavigationLink {
                        Mt5ServerPicker { name, company, _ in server = name; broker = company }
                    } label: {
                        SettingsLinkLabel(title: server.isEmpty ? "Choose your broker and server" : server,
                                          summary: server.isEmpty ? "Search by broker or server name" : broker.isEmpty ? "\(DeviceWords.press) to change" : broker)
                    }
                    TextField("Account number", text: $login).keys(.whole).frame(minHeight: Theme.minTap)
                    SecureField("MT5 password", text: $password).holds(.password).frame(minHeight: Theme.minTap)
                } footer: {
                    Text("\(DeviceWords.capital) connects straight to your broker. The password stays on \(DeviceWords.this).")
                }
                .disabled(busy)
                Section {
                    Button { connect() } label: {
                        HStack(spacing: Theme.Space.s) {
                            if busy { ProgressView() }
                            Text(busy ? "Waiting for the broker…" : "Connect").textRole(.labelL)
                        }
                        .frame(maxWidth: .infinity, minHeight: Theme.minTap - 14)
                    }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(Theme.onAccent)
                    .disabled(busy || login.isEmpty || server.isEmpty || password.isEmpty)
                    if let failure {
                        VStack(alignment: .leading, spacing: Theme.Space.xs) {
                            Text(failure.title).textRole(.titleS)
                            ProblemLine(failure.errorDescription ?? "")
                        }
                    }
                }
            }
            .navigationTitle("MT5 account")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } }
        }
        .interactiveDismissDisabled(busy)
    }

    private func connect() {
        busy = true
        failure = nil
        Task {
            failure = await model.addMt5(login: login, server: server, broker: broker, password: password)
            busy = false
            if failure == nil {
                password = ""
                done("MT5 \(login) is connected. Nothing trades on its own until you arm it.")
                dismiss()
            }
        }
    }
}

/// A new paper account: a ready-made one, or its own numbers.
struct PaperSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var done: (String) -> Void
    @State private var form = PaperForm()
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Start from") {
                    ForEach(PaperForm.presets.indices, id: \.self) { i in
                        Button(PaperForm.presets[i].label) { form.use(preset: i); problem = nil }.frame(minHeight: Theme.minTap)
                    }
                }
                Section {
                    field("Name", $form.name, nil)
                    Picker("Currency", selection: $form.currency) {
                        ForEach(["USD", "EUR", "GBP"], id: \.self) { Text($0).tag($0) }
                    }
                    field("Balance", $form.balance, .decimal)
                    field("Leverage, 1 to", $form.leverage, .decimal)
                }
                Section {
                    field("Daily loss limit %", $form.daily, .decimal)
                    field("Overall loss limit %", $form.overall, .decimal)
                    field("Profit target %", $form.goal, .decimal)
                } header: { Text("Limits") } footer: { Text("Leave a limit empty for none.") }
                Section {
                    Button { add() } label: {
                        Text(busy ? "Making it…" : "Make the account").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14)
                    }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(Theme.onAccent)
                    .disabled(busy)
                    if let problem { ProblemLine(problem) }
                }
            }
            .navigationTitle("New paper account")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } }
        }
        .interactiveDismissDisabled(busy)
    }

    private func field(_ label: String, _ text: Binding<String>, _ keys: FieldKeys? = nil) -> some View {
        LabeledContent(label) {
            if let keys {
                TextField(label, text: text).keys(keys).multilineTextAlignment(.trailing)
            } else {
                TextField(label, text: text).multilineTextAlignment(.trailing)
            }
        }
        .frame(minHeight: Theme.minTap)
    }

    private func add() {
        busy = true
        Task {
            problem = await model.addPaper(form)
            busy = false
            if problem == nil {
                done("\(form.name) is ready and in use. Its money is pretend.")
                dismiss()
            }
        }
    }
}
