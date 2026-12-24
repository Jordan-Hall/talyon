import CoreImage.CIFilterBuiltins
import DeskKit
import SwiftUI

// How a person signs in to the brand, what they let in, and their own data.

/// What a sheet on the sign-in page is for.
enum SecurityStep: String, Identifiable {
    case app, email, appOff, emailOff, codes, password, token, computer, delete
    var id: String { rawValue }
}

struct SecurityCards: View {
    @EnvironmentObject private var hub: HubModel
    @State private var security: HubSecurity?
    @State private var problem: String?
    @State private var note: String?
    @State private var step: SecurityStep?
    /// Read again whenever a sheet changed something.
    @State private var round = 0

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            if let note { NoteRow(text: note) { self.note = nil } }
            twoStep.setting("profile.twostep")
            Card("Password", note: "At least 10 characters. Your other devices are signed out and every access token is deleted.") {
                WideButton("Change password") { step = .password }
                NavigationLink { HubForgotPasswordView(email: hub.email) } label: {
                    Text("I have forgotten it").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14)
                }
                .buttonStyle(.bordered)
            }
            .setting("profile.password")
            ContactCard().setting("profile.contact")
            TokensCard(round: round) { step = .token }.setting("profile.tokens")
            ComputersCard(round: round) { step = .computer }.setting("profile.computers")
            DataCard { step = .delete }.setting("profile.data")
        }
        .task(id: "\(hub.email)|\(round)") { await load() }
        .sheet(item: $step) { which in
            SecuritySheet(step: which) { said in
                if let said { note = said }
                round += 1
                step = nil
            }
            .environmentObject(hub).sheetRoom(width: 460, height: 620)
        }
    }

    private var twoStep: some View {
        Card("Two-step sign-in", note: security?.twoStep == true ? "Signing in asks for your password and then a code."
             : "Signing in asks for your password only. Add a second step so a stolen password is not enough.") {
            if let s = security {
                method("Authenticator app", s.app, "A code from an app on your phone. Works without a connection.", on: .app, off: .appOff)
                method("Codes by email", s.email, s.emailReady || s.email ? "A code sent to \(hub.email)." : "\(hub.brandName)\u{2019}s server cannot send email yet.", on: .email, off: .emailOff, ready: s.emailReady)
                if s.twoStep {
                    Text("\(s.recoveryLeft) recovery \(s.recoveryLeft == 1 ? "code" : "codes") left. Each signs you in once if you lose your phone.").textRole(.bodyM)
                    WideButton("New recovery codes\u{2026}") { step = .codes }
                }
            } else if let problem {
                ProblemLine(problem)
                WideButton("Try again") { round += 1 }
            } else { ProgressView().frame(maxWidth: .infinity) }
        }
    }

    private func method(_ title: String, _ isOn: Bool, _ words: String, on: SecurityStep, off: SecurityStep, ready: Bool = true) -> some View {
        HStack(spacing: Theme.Space.m) {
            VStack(alignment: .leading, spacing: 2) {
                Text("\(isOn ? "\u{25CF}" : "\u{25CB}") \(title): \(isOn ? "on" : "off")").textRole(.titleS)
                Text(words).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            Spacer(minLength: 0)
            Button(isOn ? "Turn off\u{2026}" : "Turn on\u{2026}") { step = isOn ? off : on }
                .buttonStyle(.bordered).frame(minHeight: Theme.minTap).disabled(!isOn && !ready)
        }
    }

    private func load() async {
        let (read, why) = await hubLoad(hub) { try await $0.security() }
        if let read { security = read }
        problem = read == nil ? why : nil
    }
}

/// One change to how a person signs in, from the password to the codes to keep.
struct SecuritySheet: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    var step: SecurityStep
    /// Closes the sheet; the words are said on the page behind.
    var done: (String?) -> Void

    @State private var password = ""
    @State private var new = ""
    @State private var again = ""
    @State private var code = ""
    @State private var setup: AuthenticatorSetup?
    @State private var emailed = false
    @State private var codes: [String] = []
    @State private var token = ""
    @State private var name = ""
    @State private var rights: Set<String> = []
    @State private var days = 90
    @State private var computer: String?
    @State private var word = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var copied = false

    private var showsSecret: Bool { !codes.isEmpty || !token.isEmpty }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    if !codes.isEmpty { recovery } else if !token.isEmpty { newToken } else { form }
                    if let problem { ProblemLine(problem) }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(Theme.background)
            .navigationTitle(title)
            .smallTitle()
            .toolbar { if !showsSecret { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } } }
        }
        // Codes and tokens are shown once, so they are not swiped away.
        .interactiveDismissDisabled(busy || showsSecret)
    }

    private var title: String {
        switch step {
        case .app: return "Authenticator app"
        case .email: return "Codes by email"
        case .appOff, .emailOff: return "Turn it off?"
        case .codes: return "New recovery codes"
        case .password: return "Change password"
        case .token: return "New access token"
        case .computer: return "Add a computer"
        case .delete: return "Delete your account?"
        }
    }

    @ViewBuilder private var form: some View {
        switch step {
        case .app:
            if let setup { authenticator(setup) } else {
                Text("Enter your password to start.").textRole(.bodyM)
                passwordField
                go("Continue", ready: !password.isEmpty) { setup = try await $0.startAuthenticator(password: password); password = "" }
            }
        case .email:
            if emailed {
                Text("Enter the 6-digit code we sent to \(hub.email).").textRole(.bodyM)
                codeField
                go("Turn on", ready: code.count >= 6) { finish(try await $0.confirmEmailCodes(code: code), "Codes by email are on.") }
            } else {
                Text("Enter your password, and we email you a code.").textRole(.bodyM)
                passwordField
                go("Email me a code", ready: !password.isEmpty) { try await $0.startEmailCodes(password: password); password = ""; emailed = true }
            }
        case .appOff, .emailOff:
            let app = step == .appOff
            Text("Signing in will not ask for a code from \(app ? "your authenticator app" : "your email") any more.").textRole(.bodyM)
            passwordField
            go("Turn off", .danger, ready: !password.isEmpty) {
                try await $0.turnOffSecondStep(password: password, app: app)
                done(app ? "The authenticator app is off." : "Codes by email are off.")
            }
        case .codes:
            Text("Your old recovery codes stop working.").textRole(.bodyM)
            passwordField
            go("Make new codes", ready: !password.isEmpty) { finish(try await $0.newRecoveryCodes(password: password), "Your recovery codes are new.") }
        case .password:
            Text("Your other devices are signed out, and every access token is deleted.").textRole(.bodyM)
            passwordField
            SecureField("New password", text: $new).holds(.newPassword).fieldBox()
            SecureField("New password again", text: $again).holds(.newPassword).fieldBox()
            if !again.isEmpty && new != again { ProblemLine("The new passwords are not the same.") }
            else if !new.isEmpty && new.count < 10 { Text("At least 10 characters.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            go("Change password", ready: !password.isEmpty && new.count >= 10 && new == again) {
                try await $0.changePassword(current: password, new: new)
                done("Your password is changed.")
            }
        case .token: tokenForm
        case .computer: computerForm
        case .delete: deletion
        }
    }

    private var passwordField: some View { SecureField("Your \(hub.brandName) password", text: $password).holds(.password).fieldBox() }
    private var codeField: some View { TextField("6-digit code", text: $code).keys(.whole).holds(.code).autocorrectionDisabled().fieldBox() }

    private func go(_ label: String, _ kind: WideButton.Kind = .main, ready: Bool, _ run: @escaping (HubClient) async throws -> Void) -> some View {
        WideButton(busy ? "One moment\u{2026}" : label, kind) {
            guard let client = hub.client, !busy else { return }
            busy = true
            problem = nil
            Task {
                do { try await run(client) } catch { problem = HubWords.problem(error, brand: hub.brandName) }
                busy = false
            }
        }
        .disabled(busy || !ready)
    }

    /// Recovery codes come with the first second step only.
    private func finish(_ given: [String], _ words: String) {
        password = ""; code = ""
        if given.isEmpty { done(words) } else { codes = given }
    }

    @ViewBuilder private func authenticator(_ s: AuthenticatorSetup) -> some View {
        if let url = URL(string: s.link) {
            Link(destination: url) { Text("Add it to an app on this device").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14) }.buttonStyle(.bordered)
        }
        Text("Or scan this with the app on a phone:").textRole(.bodyM)
        if let picture = SecuritySheet.qr(s.link) {
            Image(decorative: picture, scale: 1).interpolation(.none).resizable().scaledToFit().frame(width: 200, height: 200)
                .padding(Theme.Space.m).background(Color.white).frame(maxWidth: .infinity)
        }
        Text("Or type this key into the app:").textRole(.bodyM)
        Text(HubSecurity.spaced(s.secret)).font(.system(.body, design: .monospaced)).textSelection(.enabled)
        copy("Copy the key", s.secret)
        Text("Then enter the 6-digit code the app shows.").textRole(.bodyM)
        codeField
        go("Turn on", ready: code.count >= 6) { finish(try await $0.confirmAuthenticator(code: code), "The authenticator app is on.") }
    }

    static func qr(_ text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let image = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)) else { return nil }
        return CIContext().createCGImage(image, from: image.extent)
    }

    private func copy(_ label: String, _ text: String) -> some View {
        WideButton(copied ? "Copied" : label) { Device.copySecret(text); copied = true }
    }

    @ViewBuilder private var recovery: some View {
        Heading("Save your recovery codes")
        Text("If you lose your phone, each of these signs you in once. Keep them somewhere safe, like a password manager. They are shown only now.").textRole(.bodyM)
        Card {
            ForEach(codes, id: \.self) { Text($0).font(.system(.body, design: .monospaced)).textSelection(.enabled) }
        }
        copy("Copy all", codes.joined(separator: "\n"))
        WideButton("I have saved them", .main) { done("Your recovery codes are new.") }
    }

    @ViewBuilder private var newToken: some View {
        Heading("Copy your token now")
        Text("It is shown only here. Keep it as private as your password.").textRole(.bodyM)
        Text(token).font(.system(.body, design: .monospaced)).textSelection(.enabled)
        copy("Copy the token", token)
        WideButton("I have saved it", .main) { done("\(name) can use your account.") }
    }

    @ViewBuilder private var tokenForm: some View {
        TextField("Name: what will use it", text: $name).autocorrectionDisabled().fieldBox()
        Card("It can read your account", note: "Also allow it to:") {
            ForEach(AccessToken.rights) { right in
                SwitchRow(right.title, note: right.note, isOn: Binding(get: { rights.contains(right.id) }, set: { if $0 { rights.insert(right.id) } else { rights.remove(right.id) } }))
            }
        }
        Card("It works for") { ChoiceList(options: AccessToken.lasts.map { (value: $0.days, label: $0.label) }, selection: $days) }
        passwordField
        go("Create it", ready: !password.isEmpty && !name.trimmingCharacters(in: .whitespaces).isEmpty) {
            name = String(name.trimmingCharacters(in: .whitespaces).prefix(60))
            token = try await $0.createAccessToken(password: password, name: name, scopes: AccessToken.rights.map(\.id).filter { rights.contains($0) }, days: days)
            password = ""
        }
    }

    @ViewBuilder private var computerForm: some View {
        if let computer {
            Heading("Add \(computer)?")
            Text("It will be able to read your account and journal. It cannot change settings, arm a device or trade. Only go on if this code is on a computer of yours.").textRole(.bodyM)
            passwordField
            go("Add computer", ready: !password.isEmpty) {
                try await $0.pairComputer(code: code, password: password)
                done("\(computer) was added.")
            }
        } else {
            Card("Set up the computer", note: "Run its command on the computer that has your AI assistant. It shows a code and waits. After that it starts by itself when you sign in to that computer. There is no Mac version yet.") {
                ForEach(OwnComputer.commands(hub.client?.root ?? ""), id: \.system) { way in
                    Text(way.system).textRole(.titleS)
                    Text(way.command).font(.system(.footnote, design: .monospaced)).textSelection(.enabled)
                    ShareLink("Send this command", item: way.command).frame(minHeight: Theme.minTap)
                }
            }
            Text("Then enter the code it shows.").textRole(.bodyM)
            TextField("Code", text: $code).keys(.letters).allCapitals().autocorrectionDisabled().fieldBox()
            go("Continue", ready: !code.trimmingCharacters(in: .whitespaces).isEmpty) {
                code = String(code.trimmingCharacters(in: .whitespaces).uppercased().prefix(12))
                computer = try await $0.lookComputer(code: code)
            }
        }
    }

    @ViewBuilder private var deletion: some View {
        Text("Your journal, charts, bookings, alerts and linked MT5 account numbers are removed for good. Records the law makes \(hub.brandName) keep, such as introducing-broker rebates, stay without your name or email.").textRole(.bodyM)
        Text("Your accounts at your broker are not touched, and open trades stay open.").textRole(.bodyM)
        passwordField
        TextField("Type DELETE to confirm", text: $word).allCapitals().autocorrectionDisabled().fieldBox()
        go("Delete my account", .danger, ready: !password.isEmpty && word.trimmingCharacters(in: .whitespaces) == "DELETE") {
            try await $0.deleteMe(password: password, confirm: word)
            done(nil)
            await hub.signOut()
        }
    }
}

/// WhatsApp and Telegram, and the link that ties a Telegram account to the login.
private struct ContactCard: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.openURL) private var openURL
    @State private var contact: HubContact?
    @State private var name = ""
    @State private var whatsapp = ""
    @State private var telegram = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var said: String?

    var body: some View {
        Card("Your details") {
            if contact != nil {
                TextField("Your name", text: $name).holds(.name).fieldBox()
                TextField("WhatsApp number, like +44 7700 900123", text: $whatsapp).asTyped().autocorrectionDisabled().fieldBox()
                TextField("Telegram username, like @yourname", text: $telegram).asTyped().autocorrectionDisabled().fieldBox()
                WideButton(busy ? "One moment\u{2026}" : "Save") { save() }.disabled(busy || !changed)
                WideButton(contact?.telegramLinked == true ? "Telegram is linked. Link again" : "Link Telegram") { link() }.disabled(busy)
                Text("This opens Telegram and asks \(hub.brandName)\u{2019}s bot to connect this login, so you can be let into the signal groups.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
            else { WideButton("Try again") { Task { await load() } } }
            if let said { Text(said).textRole(.titleS) }
            if let problem { ProblemLine(problem) }
        }
        .task(id: hub.email) { await load() }
    }

    private var changed: Bool { contact.map { $0.name != name || $0.whatsapp != whatsapp || $0.telegram != telegram } ?? false }

    private func fill(_ c: HubContact) { contact = c; name = c.name; whatsapp = c.whatsapp; telegram = c.telegram }

    private func load() async {
        let (read, why) = await hubLoad(hub) { try await $0.contact() }
        if let read { fill(read) }
        problem = why
    }

    private func save() {
        busy = true
        said = nil
        Task {
            let newName = name == contact?.name ? nil : name
            let (read, why) = await hubLoad(hub) { try await $0.saveContact(name: newName, whatsapp: whatsapp, telegram: telegram) }
            if let read { fill(read); said = "\u{2713} Saved" }
            problem = why
            busy = false
        }
    }

    private func link() {
        busy = true
        said = nil
        Task {
            let (url, why) = await hubLoad(hub) { try await $0.telegramLink() }
            problem = why
            if let url { openURL(url) }
            busy = false
        }
    }
}

private struct TokensCard: View {
    @EnvironmentObject private var hub: HubModel
    var round: Int
    var add: () -> Void
    @State private var tokens: [AccessToken]?
    @State private var problem: String?
    @State private var removing: AccessToken?
    @State private var copied = false

    var body: some View {
        Card("Access tokens", note: "Let an assistant that uses MCP read your account, and change only what you allow. Give it this address and a token.") {
            if let address = hub.client?.assistantAddress {
                Text(address).font(.system(.footnote, design: .monospaced)).textSelection(.enabled)
                WideButton(copied ? "Copied" : "Copy address") { Device.copy(address); copied = true }
            }
            ForEach(tokens ?? []) { t in
                HStack(spacing: Theme.Space.m) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(t.name).textRole(.titleS)
                        Text(t.words()).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    Spacer(minLength: 0)
                    Button("Delete\u{2026}", role: .destructive) { removing = t }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
            }
            if let tokens, tokens.isEmpty { Text("None yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            if let problem { ProblemLine(problem) }
            WideButton("New access token\u{2026}", action: add)
            Text("Changing your password or signing out everywhere deletes every token.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        .task(id: "\(hub.email)|\(round)") { await load() }
        .confirmationDialog("Delete this token?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { t in
            Button("Delete it", role: .destructive) {
                Task {
                    let (_, why) = await hubLoad(hub) { try await $0.deleteAccessToken(t.id) }
                    await load()
                    if let why { problem = why }
                }
            }
            Button("Keep it", role: .cancel) {}
        } message: { t in Text("\(t.name) can no longer use your account.") }
    }

    private func load() async {
        let (read, why) = await hubLoad(hub) { try await $0.accessTokens() }
        if let read { tokens = read }
        problem = why
    }
}

private struct ComputersCard: View {
    @EnvironmentObject private var hub: HubModel
    var round: Int
    var add: () -> Void
    @State private var computers: [OwnComputer]?
    @State private var problem: String?
    @State private var removing: OwnComputer?

    var body: some View {
        Card("Your computers", note: "Ask the AI on your own computer from any of your devices. It uses your subscription, and your sign-in stays on that computer.") {
            ForEach(computers ?? []) { c in
                HStack(spacing: Theme.Space.m) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.name).textRole(.titleS)
                        Text(c.words).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    Spacer(minLength: 0)
                    Button("Remove\u{2026}", role: .destructive) { removing = c }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
            }
            if let computers, computers.isEmpty { Text("None yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            if let problem { ProblemLine(problem) }
            WideButton("Add a computer\u{2026}", action: add)
        }
        .task(id: "\(hub.email)|\(round)") { await load() }
        .confirmationDialog("Remove this computer?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { c in
            Button("Remove it", role: .destructive) {
                Task {
                    let (_, why) = await hubLoad(hub) { try await $0.removeComputer(c.id) }
                    await load()
                    if let why { problem = why }
                }
            }
            Button("Keep it", role: .cancel) {}
        } message: { c in Text("\(c.name) can no longer use your account.") }
    }

    private func load() async {
        let (read, why) = await hubLoad(hub) { try await $0.ownComputers() }
        if let read { computers = read }
        problem = why
    }
}

/// What the brand holds: sharing totals, a copy to keep, and deleting it all.
private struct DataCard: View {
    @EnvironmentObject private var hub: HubModel
    var delete: () -> Void
    @State private var shares: Bool?
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        Card("Your data") {
            if let shares {
                SwitchRow("Share anonymous totals", note: "Adds the market, size, currency and result of your closed trades to totals for everyone. Never your name, email or account number.",
                          isOn: Binding(get: { shares }, set: { set($0) })).disabled(busy)
            }
            if let problem { ProblemLine(problem) }
            Text("Download everything \(hub.brandName) holds about you: your account, linked MT5 account numbers, journal, bookings, alerts and more. Passwords are never included.").textRole(.bodyM)
            AdminFile(title: "Prepare my data", name: "my-data.json", ask: nil) {
                guard let client = hub.client else { throw ConnectionProblem("Sign in first.") }
                return try await client.myData()
            }
            WideButton("Delete my account\u{2026}", .danger, action: delete)
        }
        .task(id: hub.email) {
            let (read, why) = await hubLoad(hub) { try await $0.sharesStats() }
            shares = read
            problem = why
        }
    }

    private func set(_ on: Bool) {
        busy = true
        Task {
            let (now, why) = await hubLoad(hub) { try await $0.setSharesStats(on) }
            if let now { shares = now }
            problem = why
            busy = false
        }
    }
}
