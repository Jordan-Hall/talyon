import DeskKit
import SwiftUI

/// Links your own Telegram to the engine on a paired computer, and chooses
/// which of its chats are read. Nothing typed here is kept in the app, and a
/// sign-in is never tried again by itself.
struct TelegramLinkView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    private enum Lane: String, CaseIterable { case all = "All", added = "Added", active = "Active", new = "Not added" }

    @State private var status: TelegramStatus?
    @State private var typed = ""
    @State private var apiId = ""
    @State private var apiHash = ""
    @State private var ownKeys = false
    @State private var phoneInstead = false
    @State private var busy = false
    @State private var problem: String?
    /// Why it could not be read; kept apart, as reading it again must not take away what went wrong with a press.
    @State private var unread: String?
    @State private var find = ""
    @State private var lane = Lane.all
    @State private var stopping = false
    /// A chat about to be set to Auto.
    @State private var auto: TelegramStatus.Chat?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    if model.mode == .inApp { elsewhere } else if model.client == nil {
                        ProblemLine("Not connected to your computer. Connect first, then link Telegram.")
                    } else { linked }
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle("Your Telegram")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .task(id: "\(model.client != nil)|\(model.mode == .desk)") {
            guard model.mode == .desk else { return }
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: status?.running == true ? 2_500_000_000 : 10_000_000_000)
            }
        }
        .confirmationDialog("Disconnect Telegram?", isPresented: $stopping, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) { act("stop") }
            Button("Stay connected", role: .cancel) {}
        } message: {
            Text("This stops this Telegram reader. Open trades and channel settings stay as they are. Your saved Telegram session is kept for next time.")
        }
        .confirmationDialog("Set this channel to Auto?", isPresented: Binding(get: { auto != nil }, set: { if !$0 { auto = nil } }), titleVisibility: .visible, presenting: auto) { chat in
            Button("Set \(chat.title) to Auto") { choose(chat, .auto) }
            Button("Keep it as it is", role: .cancel) {}
        } message: { chat in
            Text("Auto places each of \(chat.title)\u{2019}s trades without asking, and tells you after.")
        }
    }

    private var elsewhere: some View {
        Card("Not on \(DeviceWords.this)", note: "The engine in this app cannot read Telegram. Link it in the Android app, or on a computer that runs the desk and pair this app with it.") {
            WideButton("Pair a computer", .main) { dismiss(); router.open(.engine) }
        }
    }

    @ViewBuilder private var linked: some View {
        if let problem { ProblemLine(problem) }
        if let unread { ProblemLine(unread) }
        if let s = status {
            Card(s.title) {
                if !s.user.isEmpty && s.signedIn { Text("Signed in as \(s.user)").textRole(.bodyM) }
                if s.signedIn { Text("\(s.received) messages read since it started.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                if let error = s.error { ProblemLine(TelegramStatus.problem(error)) }
                if waiting(s) {
                    ProblemLine("Telegram asked for a wait until \(Date(timeIntervalSince1970: Double(s.waitUntilMs) / 1000).formatted(date: .omitted, time: .shortened)). Nothing is tried before then.")
                }
                if s.running { WideButton("Disconnect", .danger) { stopping = true }.disabled(busy) }
            }
            if !s.running { start(s) }
            if let ask = question(s) { answer(ask, s) }
            if s.running && s.step == "authorizationStateWaitRegistration" {
                Text("This number has no Telegram account yet. Make one in the Telegram app, then come back.").textRole(.bodyM)
            }
            if let link = s.qr, !phoneInstead { code(link, s) }
            if s.signedIn { chats(s) }
        } else if unread == nil { ProgressView() }
    }

    private func start(_ s: TelegramStatus) -> some View {
        let id = Int(apiId) ?? 0, keysOK = id > 0 && apiHash.count == 32 && apiHash.allSatisfy(\.isHexDigit)
        let open = ownKeys || s.error?.contains("API credentials") == true
        return Card("Connect in 3 steps", note: "1. Press Connect and enter your phone number.\n2. Type the code Telegram sends to your Telegram app.\n3. Choose the channels to read. They start Off.") {
            if open {
                Text("Your own keys come from my.telegram.org. They go to your computer and are not kept in this app.").textRole(.bodyM)
                Button("Open my.telegram.org") { if let url = URL(string: "https://my.telegram.org/apps") { openURL(url) } }.frame(minHeight: Theme.minTap)
                TextField("API ID", text: $apiId).keys(.whole).fieldBox()
                SecureField("API hash", text: $apiHash).fieldBox()
            }
            WideButton(busy ? "Starting Telegram\u{2026}" : "Connect Telegram", .main) {
                phoneInstead = false
                act("start", apiId: keysOK ? id : nil, apiHash: keysOK ? apiHash : nil)
            }
            .disabled(busy || waiting(s) || (open && !(apiId.isEmpty && apiHash.isEmpty) && !keysOK))
            if !open { Button("Use my own API keys") { ownKeys = true }.frame(minHeight: Theme.minTap) }
        }
    }

    private func question(_ s: TelegramStatus) -> TelegramStatus.Ask? {
        guard phoneInstead, s.step == "authorizationStateWaitOtherDeviceConfirmation" else { return s.ask }
        var phone = s
        phone.step = "authorizationStateWaitPhoneNumber"
        return phone.ask
    }

    private func answer(_ ask: TelegramStatus.Ask, _ s: TelegramStatus) -> some View {
        Card(ask.label, note: ask.help) {
            if ask.secret { SecureField(ask.label, text: $typed).fieldBox() } else {
                TextField(ask.label, text: $typed).keys(ask.digits ? .whole : ask.action == "email" ? .email : .letters).asTyped().fieldBox()
            }
            WideButton(busy || s.pending ? "Waiting for Telegram\u{2026}" : ask.button, .main) {
                let value = ask.clean(typed)
                typed = ""
                act(ask.action, value: value)
            }
            .disabled(busy || s.pending || waiting(s) || !ask.ready(typed))
            if s.step == "authorizationStateWaitPhoneNumber" {
                Button("Or scan a code with Telegram on your phone") { phoneInstead = false; act("qr") }.frame(minHeight: Theme.minTap).disabled(busy || s.pending || waiting(s))
            }
        }
        // What was typed for one question is never sent as the next one's answer.
        .onChange(of: ask.action) { _, _ in typed = "" }
    }

    private func code(_ link: String, _ s: TelegramStatus) -> some View {
        Card("Scan with Telegram", note: "On a phone that has Telegram: Settings, Devices, Link Desktop Device. Then scan this.") {
            if let image = SecuritySheet.qr(link) {
                Image(decorative: image, scale: 1).interpolation(.none).resizable().scaledToFit().frame(maxWidth: 240).padding(Theme.Space.m)
                    .background(Color.white).accessibilityElement().accessibilityLabel("Code to scan with Telegram")
            }
            WideButton("Use a phone number instead") { phoneInstead = true }.disabled(busy)
        }
    }

    // MARK: - chats

    private func chats(_ s: TelegramStatus) -> some View {
        let modes = Dictionary(model.signals.channels.map { ($0.id, $0.channelMode) }, uniquingKeysWith: { a, _ in a })
        let shown = s.chats.filter { c in
            let mode = modes[c.id]
            let fits = lane == .all || (lane == .added && mode != nil) || (lane == .active && mode != nil && mode != .off) || (lane == .new && mode == nil)
            return fits && (find.isEmpty || c.title.localizedCaseInsensitiveContains(find))
        }
        return Card("Your chats", note: "Off reads and records but trades nothing. Ask me asks before each trade. Auto places it and tells you after.") {
            TextField("Find a chat", text: $find).asTyped().fieldBox()
            ChoiceBar(options: Lane.allCases.map { (value: $0, label: $0.rawValue) }, selection: $lane)
            if shown.isEmpty { Text(s.chats.isEmpty ? "No chats yet. Read the list again in a moment." : "No chat matches.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(shown.prefix(200)) { chat in
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text(chat.title.isEmpty ? String(chat.id) : chat.title).textRole(.titleS)
                    ChoiceBar(options: ChannelMode.allCases.map { (value: $0, label: $0.label) },
                              selection: Binding(get: { modes[chat.id] ?? .off }, set: { mode in
                                  guard mode != modes[chat.id] ?? .off else { return }
                                  if mode == .auto { auto = chat } else { choose(chat, mode) }
                              }), enabled: !busy)
                }
            }
            if shown.count > 200 { Text("Showing the first 200. Type a name to find the rest.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            WideButton("Read the list again") { act("chats") }.disabled(busy || waiting(s))
        }
    }

    // MARK: - actions

    private func waiting(_ s: TelegramStatus) -> Bool { Double(s.waitUntilMs) > Date().timeIntervalSince1970 * 1000 }

    private func load() async {
        guard !busy, let client = model.client else { return }
        do {
            let next = try await client.telegram()
            guard model.client === client, !busy else { return }
            status = next; unread = nil
        } catch { if model.client === client { unread = "Telegram\u{2019}s state did not load. \(model.describe(error))" } }
    }

    private func act(_ action: String, value: String? = nil, apiId: Int? = nil, apiHash: String? = nil) {
        guard !busy, let client = model.client else { return }
        busy = true; problem = nil
        Task {
            do {
                status = try await client.telegram(action, value: value, apiId: apiId, apiHash: apiHash)
                if action == "start" { self.apiId = ""; self.apiHash = "" }
            } catch { problem = TelegramStatus.problem((error as? DeskError).map { $0.error.contains(" ") ? $0.error : $0.detail } ?? model.describe(error)) }
            busy = false
        }
    }

    private func choose(_ chat: TelegramStatus.Chat, _ mode: ChannelMode) {
        guard !busy, let client = model.client else { return }
        busy = true; problem = nil
        Task {
            do {
                try await client.addChannel(chat.id, name: chat.title.isEmpty ? String(chat.id) : chat.title)
                try await client.setChannelMode(chat.id, mode)
                Device.say("\(chat.title) is set to \(mode.label)")
            } catch { problem = "\(chat.title) was not changed. \(model.describe(error))" }
            await model.refreshSignals()
            busy = false
        }
    }
}
