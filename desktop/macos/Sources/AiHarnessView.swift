import DeskKit
import SwiftUI

/// A conversation with an AI program already on this Mac. It is told the market
/// and timeframe on the chart and, only when switched on, the account. It has no
/// way to trade: an order it writes down is drawn on the chart for the trader.
@MainActor
final class AiTalk: ObservableObject {
    struct Provider: Identifiable {
        var id: String, name: String, status: String, model: String, login: String, hint: String
        var ready: Bool { ["ready_subscription", "ready_api_key", "ready_local"].contains(status) }
        var words: String {
            switch status {
            case "ready_subscription": return "ready, on your subscription"
            case "ready_api_key": return "ready, with your key"
            case "ready_local": return "ready, runs on this Mac"
            case "needs_login": return "needs you to sign in"
            default: return "not installed"
            }
        }
    }
    struct Line: Identifiable {
        let id = UUID()
        var mine: Bool
        var text: String
        /// Something that happened, not something that was said.
        var isNote = false
    }
    struct Question { var id: String, words: String }

    @Published private(set) var providers: [Provider] = []
    @Published private(set) var lines: [Line] = []
    @Published private(set) var running = false
    @Published private(set) var looking = false
    @Published private(set) var question: Question?
    @Published var problem: String?
    /// A conversation belongs to one AI and one way of working: another choice starts a new one.
    @Published var provider = "claude_code" { didSet { if provider != oldValue { startOver() } } }
    @Published var mode = "plan" { didSet { if mode != oldValue { startOver() } } }

    private var thread: String?
    private var seen: Int64 = 0
    /// Goes up when a conversation ends, so an answer to the old one is dropped.
    private var turn = 0

    var chosen: Provider? { providers.first { $0.id == provider } }
    var canFork: Bool { thread != nil && !running }

    func find() async {
        guard !looking else { return }
        looking = true
        problem = nil
        do {
            providers = try await DesktopEngine.aiProviders().compactMap { o in
                guard let id = o["id"] as? String, let name = o["name"] as? String else { return nil }
                return Provider(id: id, name: name, status: o["status"] as? String ?? "", model: o["default_model"] as? String ?? "",
                                login: o["login_command"] as? String ?? "", hint: o["install_hint"] as? String ?? "")
            }
            if chosen == nil, let first = providers.first(where: \.ready) ?? providers.first { provider = first.id }
        } catch { problem = "The AI programs on this Mac could not be looked up. \(error.localizedDescription)" }
        looking = false
    }

    func startOver() {
        if running, let thread { Task { _ = await DesktopEngine.aiStop(thread) } }
        turn += 1
        thread = nil
        seen = 0
        lines = []
        question = nil
        running = false
        problem = nil
    }

    /// Everything the trader has said, to check an order against.
    var asked: [String] { lines.filter(\.mine).map(\.text) }

    func send(_ words: String, about cell: ChartDesk.Cell, account: [String: Any]?) {
        guard !running, let chosen, chosen.ready else { return }
        running = true
        problem = nil
        lines.append(Line(mine: true, text: words))
        let mine = turn
        Task {
            do {
                if self.thread == nil {
                    let made = try await DesktopEngine.aiThread(["title": "\(cell.market) \(cell.timeframe)", "provider": chosen.id, "model": chosen.model, "mode": mode])
                    guard turn == mine else { return }
                    self.thread = made
                    seen = 0
                }
                guard let talking = self.thread else { return }
                var told: [String: Any] = ["symbol": cell.market, "timeframe": cell.timeframe, "orders": AiOrder.howTo]
                if let account { told["account"] = account }
                try await DesktopEngine.aiSend(talking, words, told)
                try await listen(talking, mine)
            } catch {
                guard turn == mine else { return }
                problem = "That did not work: \(error.localizedDescription)"
                running = false
            }
        }
    }

    private func listen(_ thread: String, _ mine: Int) async throws {
        while running, turn == mine {
            let events = try await DesktopEngine.aiEvents(thread, after: seen)
            guard turn == mine else { return }
            for event in events { take(event) }
            if running { try await Task.sleep(nanoseconds: 150_000_000) }
        }
    }

    private func take(_ event: [String: Any]) {
        if let n = (event["seq"] as? NSNumber)?.int64Value { seen = max(seen, n) }
        switch event["type"] as? String {
        case "text_delta":
            let more = event["delta"] as? String ?? ""
            if let last = lines.indices.last, !lines[last].mine, !lines[last].isNote { lines[last].text += more } else { lines.append(Line(mine: false, text: more)) }
        case "tool_notice":
            if let name = event["name"] as? String { lines.append(Line(mine: false, text: "It used \(name).", isNote: true)) }
        case "approval_requested":
            if let id = event["approval_id"] as? String { question = Question(id: id, words: event["summary"] as? String ?? "Use one of the app\u{2019}s tools?") }
        case "turn_error":
            problem = event["message"] as? String ?? "The AI stopped without saying why."
            question = nil
            running = false
        case "approval_resolved":
            if event["approval_id"] as? String == question?.id { question = nil }
        case "turn_completed":
            // Some programs only send the whole answer at the end.
            if lines.last.map({ $0.mine || $0.isNote }) == true, let text = event["text"] as? String, !text.isEmpty { lines.append(Line(mine: false, text: text)) }
            question = nil
            running = false
        case "turn_cancelled":
            question = nil
            running = false
        default: break
        }
    }

    func answer(_ yes: Bool) {
        guard let question, let thread else { return }
        self.question = nil
        Task {
            do { try await DesktopEngine.aiAnswer(thread, question.id, yes) } catch { problem = "Your answer did not arrive: \(error.localizedDescription)" }
        }
    }

    func stop() {
        guard let thread else { return }
        question = nil
        // The answer ends when the AI says it has stopped; ending it here would leave that message for the next one.
        Task { if await !DesktopEngine.aiStop(thread) { problem = "It could not be stopped. It may have just finished." } }
    }

    func fork(about cell: ChartDesk.Cell) {
        guard let thread else { return }
        Task {
            do {
                self.thread = try await DesktopEngine.aiFork(thread, title: "\(cell.market) copy")
                seen = 0
                lines.append(Line(mine: false, text: "This is a copy now. The first conversation stays as it was.", isNote: true))
            } catch { problem = "The conversation was not copied: \(error.localizedDescription)" }
        }
    }
}

struct AiHarnessView: View {
    @EnvironmentObject private var session: MacSession
    @EnvironmentObject private var model: AppModel
    @Environment(\.openWindow) private var openWindow
    @StateObject private var talk = AiTalk()
    /// Off until asked for: the account goes to the company that runs the AI.
    @AppStorage("aiSeesAccount") private var seesAccount = false
    @State private var draftProblem: String?
    @State private var words = ""

    var body: some View {
        let cell = session.looking
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            Text("It uses an AI program you already have on this Mac. It is told which market and timeframe your chart shows. It can write an order down for you to check, but it cannot place one.")
                .textRole(.bodyM).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true)
            HStack {
                Picker("AI", selection: $talk.provider) {
                    if talk.providers.isEmpty { Text(talk.looking ? "Looking\u{2026}" : "None found").tag(talk.provider) }
                    ForEach(talk.providers) { Text("\($0.name), \($0.words)").tag($0.id) }
                }
                Button("Look again") { Task { await talk.find() } }.disabled(talk.looking)
            }
            SwitchRow("Let it see this account", note: "Your balance, open trades and waiting orders, without your name or number. They go to the company that runs the AI you choose.", isOn: $seesAccount)
            ChoiceBar(options: [(value: "plan", label: "Only answer"), (value: "approval_required", label: "Its usual limits"), (value: "auto", label: "May change files")], selection: $talk.mode)
            if let now = talk.chosen, !now.ready {
                ProblemLine(now.status == "needs_login" && !now.login.isEmpty ? "\(now.name) needs you to sign in. Run \u{201C}\(now.login)\u{201D} in Terminal, then press Look again."
                    : "\(now.name) is not installed on this Mac. \(now.hint)")
            }
            transcript
            if let question = talk.question {
                Card("It asks to do this") {
                    Text(question.words).textRole(.bodyM)
                    HStack(spacing: Theme.Space.s) {
                        WideButton("Allow it", .main) { talk.answer(true) }
                        WideButton("Do not") { talk.answer(false) }
                    }
                }
            }
            order
            if let problem = talk.problem { ProblemLine(problem) }
            HStack(spacing: Theme.Space.s) {
                TextField("Ask about \(marketName(cell.market)), \(ChartWords.timeframe(cell.timeframe))", text: $words).fieldBox().onSubmit(send)
                if talk.running { Button("Stop") { talk.stop() } } else {
                    Button("Send", action: send).buttonStyle(.borderedProminent).foregroundStyle(Theme.onAccent)
                        .disabled(talk.chosen?.ready != true || words.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .padding(Theme.Space.l)
        .frame(minWidth: 420, minHeight: 460)
        .background(Theme.background)
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button("Start over") { talk.startOver() }.disabled(talk.lines.isEmpty)
                Button("Carry on in a copy") { talk.fork(about: cell) }.disabled(!talk.canFork)
            }
        }
        .task { if talk.providers.isEmpty { await talk.find() } }
    }

    private var transcript: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.m) {
                    if talk.lines.isEmpty {
                        Text("Ask about the market on your chart, a script or how much to risk.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    }
                    ForEach(talk.lines) { line in
                        VStack(alignment: .leading, spacing: 2) {
                            if !line.isNote { Text(line.mine ? "You" : talk.chosen?.name ?? "AI").textRole(.labelM).foregroundStyle(Theme.textMuted) }
                            Text(line.mine || line.isNote ? line.text : AiOrder.shown(line.text)).textRole(line.isNote ? .bodyS : .bodyL).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        }
                        .id(line.id)
                    }
                    if talk.running, talk.question == nil { ProgressView().controlSize(.small).accessibilityLabel("Thinking") }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onChange(of: talk.lines.last?.text) { _, _ in if let last = talk.lines.last { proxy.scrollTo(last.id, anchor: .bottom) } }
        }
        .frame(maxHeight: .infinity)
    }

    /// The order in the last answer, as a card. Pressing it only draws it.
    @ViewBuilder private var order: some View {
        if !talk.running, let last = talk.lines.last(where: { !$0.isNote }), !last.mine, let r = AiOrder.read(last.text, asked: talk.asked) {
            Card("An order to check") {
                Text(r.words).textRole(.titleM)
                if !r.leftOut.isEmpty { Text("Left out, because you did not ask for it: \(r.leftOut.joined(separator: ", ")).").textRole(.bodyM) }
                if let draftProblem { ProblemLine(draftProblem) }
                WideButton("Draw it on the chart", .main) { draw(r) }
                Text("Nothing is sent. You check it on the chart, change it, and send it yourself.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func draw(_ r: AiOrder.Reading) {
        guard let state = model.state, let account = model.account else { draftProblem = "Connect an account first."; return }
        switch AiOrder.draft(r, state: state, account: account, lots: { ChartLots.read($0, $1) }) {
        case .failure(let why): draftProblem = why.message
        case .success(let draft):
            draftProblem = nil
            session.draft = draft
            openWindow(id: "main", value: session.inFront)
        }
    }

    private func send() {
        let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !talk.running, talk.chosen?.ready == true else { return }
        words = ""
        draftProblem = nil
        talk.send(text, about: session.looking, account: seesAccount ? model.state.map { AiOrder.account($0, paper: model.onPaper) } : nil)
    }
}
