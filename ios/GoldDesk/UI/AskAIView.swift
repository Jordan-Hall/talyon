import DeskKit
import SwiftUI

/// What the brand's AI makes of a market, and questions to it. It never places
/// anything: an idea is drawn on the chart, where the trader checks and sends it.
struct AskAIView: View {
    private static let quick = ["What is XAUUSD doing right now?", "Mark support and resistance on NAS100", "What size fits a $1,000 account?", "I lost three trades in a row. What should I do?", "How do I test a strategy properly?"]
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var record: AiRecord?
    @State private var symbol = "XAUUSD"
    @State private var hold = AiHold.auto
    @State private var limits = AiLimits()
    @State private var limitProblem: String?
    @State private var view: AiView?
    @State private var all: [AiView] = []
    @State private var answers: [AiAnswer] = []
    @State private var question = ""
    @State private var busy = ""
    @State private var problem: String?
    /// Only the newest answer changes the view.
    @State private var turn = 0

    var body: some View {
        MemberPage(why: "Ask AI opens once you are signed in.") {
            Text("What the AI makes of a market, how it did on data it had not seen, and answers to your questions. It can be wrong, and it never places a trade.")
                .textRole(.bodyM).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true)
            if let problem { ProblemLine(problem) }
            if let record {
                if record.symbols.isEmpty { AdminEmpty("The AI covers no markets at the moment.") } else {
                    asking
                    look(record)
                    if !all.isEmpty { everyMarket }
                    limitsCard
                    tested(record)
                }
            } else if problem == nil { ProgressView().frame(maxWidth: .infinity) } else { WideButton("Try again") { Task { await load() } } }
        }
        .task(id: hub.signedIn) { await load() }
    }

    private var asking: some View {
        Card("Ask a question") {
            TextField("Should I buy \(marketName(symbol)) now?", text: $question, axis: .vertical).lineLimit(1...5).padding(.vertical, Theme.Space.s).fieldBox()
            WideButton(busy == "ask" ? "Thinking\u{2026}" : "Ask", .main) { ask(question) }.disabled(!busy.isEmpty || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            DisclosureGroup("Questions to start with") {
                ForEach(Self.quick, id: \.self) { q in WideButton(q) { ask(q) }.disabled(!busy.isEmpty) }
            }
            ForEach(answers) { a in
                Divider()
                Text("You: \(a.question)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                Text(a.answer).textRole(.bodyL).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                bullets(a.bullets)
                if !a.tip.isEmpty { Text(a.tip).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
        }
    }

    private func look(_ record: AiRecord) -> some View {
        Card("The AI\u{2019}s view") {
            Picker("Market", selection: $symbol) { ForEach(record.symbols, id: \.self) { Text(marketName($0)).tag($0) } }.longPicker().frame(minHeight: Theme.minTap)
            Text("Looks at candles of").textRole(.labelM).foregroundStyle(Theme.textMuted)
            ChoiceBar(options: AiHold.allCases.map { (value: $0, label: $0.label) }, selection: $hold)
            WideButton(busy == "view" ? "Looking\u{2026}" : "Get its view", .main) {
                let market = symbol
                work("view") { client in let v = try await client.aiView(market, hold, limits); return { view = v; if v == nil { problem = "The AI gave no view." } } }
            }
            .disabled(!busy.isEmpty)
            WideButton(busy == "scan" ? "Looking at each\u{2026}" : "Look at every market") {
                work("scan") { client in let rows = try await client.aiScan(); return { all = rows; if rows.isEmpty { problem = "Nothing came back." } } }
            }
            .disabled(!busy.isEmpty)
            WideButton("Open its chart") { router.open(market: broker(symbol) ?? symbol) }
            if let view { Divider(); idea(view) }
        }
    }

    @ViewBuilder private func idea(_ v: AiView) -> some View {
        Text("\(marketName(v.symbol)): \(v.call)").textRole(.titleM)
        Text(v.explanation).textRole(.bodyL).fixedSize(horizontal: false, vertical: true)
        if v.action == "BUY" || v.action == "SELL" {
            KeyValueRow(key: "Chances", value: v.chances)
            KeyValueRow(key: "Entry", value: AiView.price(v.entry))
            KeyValueRow(key: "Its stop", value: AiView.price(v.stop))
            KeyValueRow(key: "Its target", value: "\(AiView.price(v.target)) (\(Format.number(v.reward))R)")
            KeyValueRow(key: "Discipline", value: "\(Format.number(v.score, digits: 0)) of 100")
        }
        if !v.rule.isEmpty { Text("Rule that fits now: \(v.rule)").textRole(.bodyM) }
        if let e = v.exit {
            DisclosureGroup("Where it would get out") { bullets(["Stop: \(e.stop)", "First target: \(e.first)", "Second target: \(e.second)", "Breakeven: \(e.breakeven)", "Trailing: \(e.trailing)"]) }
        }
        if !v.drivers.isEmpty { DisclosureGroup("What moved it most") { bullets(v.drivers) } }
        if !v.blocks.isEmpty { ProblemLine("Why it holds back"); bullets(v.blocks) }
        draw(v)
    }

    /// The same as the web: an AI idea is tried on a paper account, inside its limits.
    @ViewBuilder private func draw(_ v: AiView) -> some View {
        if v.action == "BUY" || v.action == "SELL" {
            if !v.allowed { AdminEmpty("It is held back by the limits below, so it is not offered as a trade.") }
            else if !model.onPaper { AdminEmpty("To try this without real money, switch to a paper account.") }
            else {
                WideButton("Draw it on the chart", .main) { open(v, levels: false) }
                WideButton("Draw it with its stop and target") { open(v, levels: true) }
                AdminEmpty("You can change every part of it there, and nothing is sent until you send it.")
            }
        }
    }

    private func open(_ v: AiView, levels: Bool) {
        guard let state = model.state, let account = model.account else { problem = "The paper account is not open yet."; return }
        let order = AiOrder.Reading(symbol: v.symbol, buy: v.isBuy, stop: levels && v.stop > 0 ? v.stop : nil, target: levels && v.target > 0 ? v.target : nil)
        switch AiOrder.draft(order, state: state, account: account, lots: { ChartLots.read($0, $1) }) {
        case .success(let draft): problem = nil; router.open(draft: draft)
        case .failure(let why): problem = why.message
        }
    }

    private var everyMarket: some View {
        Card("Every market") {
            ForEach(all.sorted { ($0.action == "WAIT" ? 1 : 0, $0.symbol) < ($1.action == "WAIT" ? 1 : 0, $1.symbol) }) { v in
                Button { turn += 1; view = v; symbol = v.symbol } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(marketName(v.symbol)): \(v.call)").textRole(.titleS).foregroundStyle(Theme.text)
                        Text(v.action == "WAIT" ? v.explanation : "Entry \(AiView.price(v.entry)), stop \(AiView.price(v.stop)), target \(AiView.price(v.target)) (\(Format.number(v.reward))R)")
                            .textRole(.bodyS).foregroundStyle(Theme.textMuted).multilineTextAlignment(.leading)
                    }
                    .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Shows its view above")
            }
        }
    }

    private var limitsCard: some View {
        Card {
            DisclosureGroup("Limits for the AI\u{2019}s ideas") {
                Text("They decide when the AI says wait. They are not your trading rules: those are on Non-negotiables.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                ForEach(AiLimits.all) { l in NumberRow(label: l.label, value: limits[l.key]) { limitProblem = limits.set(l.key, $0) } }
                if let limitProblem { ProblemLine(limitProblem) }
            }
        }
    }

    private func tested(_ r: AiRecord) -> some View {
        Card("Models and rules that may make calls", note: "Past results do not promise future ones.") {
            if r.models.isEmpty && r.rules.isEmpty {
                Text("None of its models or rules has proven that it makes money, so none of them gives buy or sell calls. It still describes markets, levels, risk and size.").textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
            }
            part("Models", r.models)
            part("Rules it found", r.rules)
            part("Strategies to learn from", r.lessons)
        }
    }

    @ViewBuilder private func part(_ title: String, _ lines: [AiRecord.Line]) -> some View {
        if !lines.isEmpty {
            DisclosureGroup("\(title) (\(lines.count))") {
                ForEach(lines) { l in
                    VStack(alignment: .leading, spacing: Theme.Space.xs) {
                        Text(l.title).textRole(.titleS)
                        Text(l.words).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                        if !l.pine.isEmpty { ShareLink("Copy or send its Pine script", item: l.pine) }
                        if !l.rust.isEmpty { ShareLink("Copy or send its Rust code", item: l.rust) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, Theme.Space.xs)
                }
            }
        }
    }

    private func bullets(_ lines: [String]) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in Text("\u{2022} \(line)").textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func broker(_ name: String) -> String? { model.state.flatMap { BrandSymbols.resolve(name, broker: $0.specs.keys.sorted()) } }

    private func ask(_ words: String) {
        let market = symbol
        work("ask") { client in
            let a = try await client.aiAsk(words, market, hold, limits)
            return {
                answers = Array(([a] + answers).prefix(12))
                if let v = a.view { view = v; if record?.symbols.contains(v.symbol) == true { symbol = v.symbol } }
                question = ""
            }
        }
    }

    private func work(_ what: String, _ run: @escaping (HubClient) async throws -> () -> Void) {
        guard busy.isEmpty, let client = hub.client else { return }
        busy = what; problem = nil; turn += 1
        let mine = turn
        Task {
            do { let show = try await run(client); if mine == turn { show() } } catch { problem = HubWords.problem(error, brand: hub.brandName) }
            busy = ""
        }
    }

    private func load() async {
        guard hub.signedIn else { return }
        if let paper = model.paperAccount { limits.today(paper) }
        let got = await hubLoad(hub) { try await $0.aiRecord() }
        if let r = got.0 { record = r; if !r.symbols.contains(symbol), let first = r.symbols.first { symbol = first } }
        problem = got.1
    }
}
