import Charts
import DeskKit
import SwiftUI

/// Pine Studio: write a script, test it on real candles, and put it on the chart.
struct PineStudioView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router

    @State private var source = Self.starter
    @State private var market = ""
    @State private var timeframe = "M15"
    /// Charges the spread and overnight swap; without them results match TradingView.
    @State private var withCosts = true
    @State private var balance = "10000"
    @State private var spread = "0.25"
    @State private var running = false
    @State private var problem: String?
    @State private var note: String?
    @State private var result: LocalPineEngine.BacktestSummary?
    /// The saved script being changed.
    @State private var editing: String?
    /// What the editor held when it was last saved or opened.
    @State private var savedSource = Self.starter
    @State private var opening: ChartScript?
    @State private var deleting: ChartScript?

    private static let tokens = [":=", "=>", "[1]", "ta.", "strategy.", "input.", "plot(", "na"]

    private static let starter = """
//@version=5
strategy("EMA Crossover ATR", overlay=true, initial_capital=10000)
fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
fast = ta.ema(close, fastLen)
slow = ta.ema(close, slowLen)
atrV = ta.atr(atrLen)
plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)
if ta.crossover(fast, slow)
    strategy.entry("Long", strategy.long)
    strategy.exit("L-Exit", "Long", stop=close - atrV * 1.5, limit=close + atrV * 3.0)
if ta.crossunder(fast, slow)
    strategy.entry("Short", strategy.short)
    strategy.exit("S-Exit", "Short", stop=close + atrV * 1.5, limit=close - atrV * 3.0)
"""

    private var markets: [String] {
        let known = model.markets.offer(model.state?.specs.keys.sorted() ?? []).map { model.markets.label($0) }
        let all = known.isEmpty ? MarketsView.usual : known
        return market.isEmpty || all.contains(market) ? all : [market] + all
    }
    private var mine: [ChartScript] { desk.live.scripts + desk.live.shelf }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if !mine.isEmpty { saved }
                editor
                test
                if let result { report(result) }
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .hidesKeyboardOnScroll()
        .task { await desk.load() }
        .onAppear {
            if market.isEmpty { market = desk.cells.first?.market ?? markets.first ?? "XAUUSD" }
            takeSent()
        }
        .onChange(of: desk.toEdit) { _, _ in takeSent() }
        .confirmationDialog("Leave your changes?", isPresented: Binding(get: { opening != nil }, set: { if !$0 { opening = nil } }), titleVisibility: .visible, presenting: opening) { script in
            Button("Leave them", role: .destructive) { load(script) }
            Button("Keep editing", role: .cancel) {}
        } message: { _ in Text("What you have written is not saved. Put it on the chart to keep it.") }
        .confirmationDialog("Delete this script?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { script in
            Button("Delete", role: .destructive) { delete(script) }
            Button("Keep it", role: .cancel) {}
        } message: { Text("\($0.title) and its code go from every device you are signed in on.") }
    }

    // MARK: - my scripts

    private var saved: some View {
        Card("My scripts") {
            ForEach(mine) { script in
                let on = desk.live.scripts.contains { $0.id == script.id }
                VStack(alignment: .leading, spacing: 0) {
                    Toggle(isOn: Binding(get: { on }, set: { want in desk.change { if want { $0.putOn(script) } else { $0.takeOff(script: script.id) } } })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(script.title).textRole(.bodyL)
                            Text(on ? "On the chart" : "Not on the chart").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        }
                    }
                    .frame(minHeight: Theme.minTap)
                    HStack(spacing: Theme.Space.s) {
                        WideButton(editing == script.id ? "Editing" : "Edit") { ask(script) }.disabled(editing == script.id)
                        WideButton("Delete\u{2026}", .danger) { deleting = script }
                    }
                }
            }
        }
    }

    // MARK: - writing

    private var editor: some View {
        Card(editing.flatMap { id in mine.first { $0.id == id }?.title } ?? "New script") {
            HStack(spacing: Theme.Space.s) {
                WideButton("Paste") { if let text = Device.clipboard, !text.isEmpty { source += text } }
                WideButton("New script") { ask(ChartScript(id: "", title: "", source: Self.starter)) }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Theme.Space.s) {
                    ForEach(Self.tokens, id: \.self) { token in
                        Button { source += token } label: { Text(token).font(.system(.body, design: .monospaced)).frame(minWidth: 30, minHeight: 30) }.buttonStyle(.bordered)
                    }
                }
            }
            TextEditor(text: $source)
                .font(.system(.footnote, design: .monospaced))
                .autocorrectionDisabled()
                .asTyped()
                .frame(height: 280)
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
                .accessibilityLabel("Script")
            if let problem { ProblemLine(problem) }
            if let note { Text(note).textRole(.bodyM) }
            WideButton(running ? "Working\u{2026}" : editing == nil ? "Put on the chart" : "Save on the chart", .main) { Task { await put() } }.disabled(running)
            WideButton("Open the chart") { router.open(.chart) }
        }
    }

    // MARK: - testing

    private var test: some View {
        Card("Test it", note: "Runs a strategy over this market\u{2019}s last 1,000 candles. Past results do not say what comes next.") {
            HStack {
                Picker("Market", selection: $market) { ForEach(markets, id: \.self) { Text(marketName($0)).tag($0) } }
                Picker("Timeframe", selection: $timeframe) { ForEach(ChartDesk.timeframes, id: \.self) { Text(ChartWords.timeframe($0)).tag($0) } }
            }
            .frame(minHeight: Theme.minTap)
            ChoiceBar(options: [(value: true, label: "With costs"), (value: false, label: "As TradingView")], selection: $withCosts)
            Text(withCosts ? "Takes off the spread, and swap for trades held overnight." : "No spread or swap, so it can be compared with TradingView.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            LabeledContent("Starting balance") { TextField("10000", text: $balance).keys(.decimal).multilineTextAlignment(.trailing).fieldBox().frame(width: 130) }
            if withCosts { LabeledContent("Spread, in price") { TextField("0.25", text: $spread).keys(.decimal).multilineTextAlignment(.trailing).fieldBox().frame(width: 130) } }
            WideButton(running ? "Working\u{2026}" : "Run the test", .main) { Task { await run() } }.disabled(running)
        }
    }

    private func report(_ r: LocalPineEngine.BacktestSummary) -> some View {
        Card(r.title) {
            if r.nonRepainting { Text("\u{2713} Does not change past signals").textRole(.bodyM) } else {
                ProblemLine("This script can change its past signals, so the test may look better than live trading would.")
                ForEach(r.repaintWarnings, id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            MoneyText(value: r.netProfit, currency: "", role: .display)
            HStack {
                Metric(label: "Return", value: "\(Format.signed(r.returnPct, digits: 1))%", tone: Tone(r.returnPct))
                Metric(label: "Trades", value: "\(r.totalTrades)")
                Metric(label: "Won", value: "\(Format.number(r.winRatePct, digits: 1))%")
            }
            HStack {
                Metric(label: "Won per 1 lost", value: Format.number(r.profitFactor))
                Metric(label: "Deepest fall", value: "\(Format.number(r.maxDrawdownPct, digits: 1))%")
            }
            HStack {
                Metric(label: "Sharpe", value: Format.number(r.sharpe))
                Metric(label: "Sortino", value: Format.number(r.sortino))
            }
            if !r.robustnessVerdict.isEmpty {
                Text("\(r.robustnessVerdict). On candles kept back from the test it won \(Format.number(r.walkForwardPf)) per 1 lost.").textRole(.bodyM)
            }
            if r.equityCurve.count >= 2 {
                Chart(Array(r.equityCurve.enumerated()), id: \.offset) { point in
                    LineMark(x: .value("Step", point.offset), y: .value("Balance", point.element)).foregroundStyle(Theme.accent)
                }
                .chartXAxis(.hidden)
                .chartYScale(domain: .automatic(includesZero: false))
                .frame(height: 140)
                .accessibilityLabel("Balance over the test")
                .accessibilityValue("From \(Format.number(r.equityCurve.first ?? 0)) to \(Format.number(r.equityCurve.last ?? 0))")
            }
        }
    }

    // MARK: - actions

    private func takeSent() {
        guard let script = desk.toEdit else { return }
        desk.toEdit = nil
        ask(script)
    }
    private func ask(_ script: ChartScript) { if source == savedSource { load(script) } else { opening = script } }
    private func load(_ script: ChartScript) {
        source = script.source
        savedSource = script.source
        editing = mine.contains { $0.id == script.id } ? script.id : nil
        problem = nil; note = nil; result = nil
    }
    private func delete(_ script: ChartScript) {
        desk.change { live in
            live.scripts.removeAll { $0.id == script.id }
            live.shelf.removeAll { $0.id == script.id }
            live.hidden.remove("script:\(script.id)")
        }
        if editing == script.id { editing = nil }
    }

    /// Real candles only: a test on made-up ones would mean nothing.
    private func candles() async throws -> [CoreBar] {
        let bars = ChartMath.clean(try await model.bars(model.markets.broker(market) ?? market, timeframe, count: 1000))
        guard bars.count > 1 else { throw TradeProblem("There are no candles for \(marketName(market)) to run this on.") }
        return bars
    }

    private func run() async {
        guard let capital = TypedNumber.read(balance), capital > 0 else { problem = "Type a starting balance above 0."; return }
        guard let cost = TypedNumber.read(spread) else { problem = "Type the spread as a number."; return }
        running = true; problem = nil; note = nil; result = nil
        defer { running = false }
        do {
            result = try await LocalPineEngine.backtest(source: source, symbol: market, tf: timeframe, bars: try await candles(), realTicks: withCosts,
                                                        initialCapital: capital, spread: withCosts ? cost : 0)
        } catch { problem = model.describe(error) }
    }

    private func put() async {
        running = true; problem = nil; note = nil
        defer { running = false }
        let code = source
        do {
            let chart = try await LocalPineEngine.chart(source: code, symbol: market, tf: timeframe, bars: try await candles(), inputs: [:])
            let drawn = ScriptDrawing.read(chart, id: "script", title: "Script", bars: [])
            if let wrong = drawn.problem { problem = wrong; return }
            var script = mine.first { $0.id == editing } ?? ChartScript(title: drawn.title, source: code)
            script.title = drawn.title; script.source = code; script.overlay = drawn.overlay
            let ready = script
            desk.change { live in
                if let i = live.scripts.firstIndex(where: { $0.id == ready.id }) { live.scripts[i] = ready } else { live.putOn(ready) }
            }
            editing = ready.id
            savedSource = code
            note = "\(drawn.title) is on the chart, \(drawn.overlay ? "over the candles" : "in a pane of its own")."
        } catch { problem = model.describe(error) }
    }
}
