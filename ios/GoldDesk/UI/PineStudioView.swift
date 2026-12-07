import Charts
import DeskKit
import SwiftUI

/// Native iOS Pine Script v4/v5/v6 Studio & Dual-Mode Strategy Backtester.
struct PineStudioView: View {
    @EnvironmentObject private var model: AppModel
    var initialSource: String?
    var onApplyPlots: (([LocalPineEngine.PinePlot]) -> Void)?

    @State private var source: String = Self.defaultStarter
    @State private var symbol = "XAUUSD"
    @State private var timeframe = "M15"
    @State private var realTickMode = false
    @State private var initialCapital = "10000"
    @State private var spread = "0.25"
    @State private var running = false
    @State private var error: String?
    @State private var notice: String?
    @State private var result: LocalPineEngine.BacktestSummary?
    @State private var editingId: String?
    @State private var savedScripts: [LocalPineEngine.SavedPineChartScript] = LocalPineEngine.PineChartScriptStore.load()

    private static let symbols = ["XAUUSD", "BTCUSD", "EURUSD", "GBPUSD", "US500", "NAS100"]
    private static let tfs = ["M1", "M5", "M15", "H1", "H4", "D1"]
    private static let quickTokens = [":=", "=>", "[1]", "ta.", "strategy.", "input.", "plot(", "na"]

    private static let defaultStarter = """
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

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                // Mode & market selectors
                Picker("Backtest mode", selection: $realTickMode) {
                    Text("Standard Bar (1:1)").tag(false)
                    Text("Real-Tick Truth").tag(true)
                }
                .pickerStyle(.segmented)

                HStack(spacing: 10) {
                    Picker("Market", selection: $symbol) {
                        ForEach(Self.symbols, id: \.self) { Text($0).tag($0) }
                    }.pickerStyle(.menu)
                    Picker("TF", selection: $timeframe) {
                        ForEach(Self.tfs, id: \.self) { Text($0).tag($0) }
                    }.pickerStyle(.menu)
                    Spacer()
                    Button("Paste Pine") {
                        if let text = UIPasteboard.general.string, !text.isEmpty { source = text }
                    }.buttonStyle(.bordered)
                }

                HStack(spacing: 10) {
                    TextField("Balance", text: $initialCapital)
                        .keyboardType(.decimalPad).textFieldStyle(.roundedBorder)
                    TextField("Spread", text: $spread)
                        .keyboardType(.decimalPad).textFieldStyle(.roundedBorder)
                    Button(running ? "Running…" : "▶ Test") {
                        Task { await runBacktest() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(running)
                }

                HStack(spacing: 10) {
                    Button(editingId == nil ? "+ Add to chart" : "Update on chart") {
                        Task { await applyCustomChart() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(running)
                    if editingId != nil {
                        Button("New") { editingId = nil }
                            .buttonStyle(.bordered)
                    }
                    if let notice {
                        Text(notice).font(.caption).foregroundStyle(Theme.up)
                    }
                }

                if !savedScripts.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(savedScripts) { sc in
                                Button((sc.enabled ? "● " : "○ ") + sc.title) {
                                    toggleSavedScript(sc.id)
                                }
                                .font(.caption)
                                .buttonStyle(.bordered)
                                Button("Edit") {
                                    editingId = sc.id
                                    source = sc.source
                                }
                                .font(.caption)
                                .buttonStyle(.bordered)
                                Button("×") {
                                    removeSavedScript(sc.id)
                                }
                                .font(.caption)
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }

                // Quick-symbol touch bar
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(Self.quickTokens, id: \.self) { tok in
                            Button(tok) { source += tok }
                                .font(.system(.caption, design: .monospaced))
                                .buttonStyle(.bordered)
                        }
                    }
                }

                TextEditor(text: $source)
                    .font(.system(.footnote, design: .monospaced))
                    .frame(minHeight: 190)
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(Theme.outline))

                if let error {
                    Text("▲ \(error)").font(.footnote).foregroundStyle(Theme.down)
                }

                if let r = result {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text(r.title).font(.headline)
                            Spacer()
                            Text(r.nonRepainting ? "● Non-repainting" : "▲ Repaint warning")
                                .font(.caption)
                                .foregroundStyle(r.nonRepainting ? Theme.up : .orange)
                        }
                        HStack {
                            metric("Net P&L", String(format: "%+.2f (%+.1f%%)", r.netProfit, r.returnPct), r.netProfit >= 0 ? Theme.up : Theme.down)
                            Spacer()
                            metric("Profit Factor", String(format: "%.2f", r.profitFactor), r.profitFactor >= 1.2 ? Theme.up : .orange)
                            Spacer()
                            metric("Max DD", String(format: "%.1f%%", r.maxDrawdownPct), r.maxDrawdownPct <= 15 ? Theme.up : Theme.down)
                        }
                        HStack {
                            metric("Win Rate", String(format: "%.1f%%", r.winRatePct), Theme.text)
                            Spacer()
                            metric("Sharpe / Sortino", String(format: "%.2f / %.2f", r.sharpe, r.sortino), Theme.text)
                            Spacer()
                            metric("Trades", "\(r.totalTrades)", Theme.text)
                        }
                        if !r.robustnessVerdict.isEmpty {
                            Text("\(r.robustnessVerdict) · OOS PF \(String(format: "%.2f", r.walkForwardPf))")
                                .font(.caption).foregroundStyle(Theme.textMuted)
                        }
                        if r.equityCurve.count >= 2 {
                            Chart(Array(r.equityCurve.enumerated()), id: \.offset) { idx, val in
                                LineMark(x: .value("Bar", idx), y: .value("Equity", val))
                                    .foregroundStyle(r.netProfit >= 0 ? Theme.up : Theme.down)
                            }
                            .frame(height: 120)
                        }
                        if let onApplyPlots, !r.plots.isEmpty {
                            Button("Apply Pine overlay to Chart") { onApplyPlots(r.plots) }
                                .buttonStyle(.borderedProminent)
                        }
                    }
                    .padding(12)
                    .background(RoundedRectangle(cornerRadius: 12).stroke(Theme.outline))
                }
            }
            .padding(16)
        }
        .navigationTitle("Pine Studio")
        .onAppear {
            if let initialSource, !initialSource.isEmpty { source = initialSource }
        }
    }

    private func metric(_ title: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.caption2).foregroundStyle(Theme.textMuted)
            Text(value).font(.subheadline.bold()).foregroundStyle(color).figures()
        }
    }

    @MainActor private func runBacktest() async {
        running = true; error = nil
        defer { running = false }
        var bars: [CoreBar] = []
        if let client = model.client, model.connected {
            bars = (try? await client.bars(symbol: symbol, timeframe: timeframe, count: 500)) ?? []
        }
        if bars.isEmpty {
            let now = Int64(Date().timeIntervalSince1970)
            var p = 2650.0
            bars = (0..<300).map { i in
                let o = p
                let c = 2650.0 + Double(i) * 0.2 + sin(Double(i) * 0.15) * 7.0
                p = c
                return CoreBar(time: now - Int64((300 - i) * 900), open: o, high: max(o, c) + 3.0, low: min(o, c) - 3.0, close: c, volume: 120.0)
            }
        }
        do {
            let res = try await LocalPineEngine.backtest(
                source: source,
                symbol: symbol,
                tf: timeframe,
                bars: bars,
                realTicks: realTickMode,
                initialCapital: Double(initialCapital) ?? 10_000,
                spread: Double(spread) ?? 0.25
            )
            result = res
        } catch {
            self.error = error.localizedDescription
        }
    }

    @MainActor private func applyCustomChart() async {
        running = true; error = nil; notice = nil
        defer { running = false }
        var bars: [CoreBar] = []
        if let client = model.client, model.connected {
            bars = (try? await client.bars(symbol: symbol, timeframe: timeframe, count: 500)) ?? []
        }
        if bars.isEmpty {
            let now = Int64(Date().timeIntervalSince1970)
            var p = 2650.0
            bars = (0..<300).map { i in
                let o = p
                let c = 2650.0 + Double(i) * 0.2 + sin(Double(i) * 0.15) * 7.0
                p = c
                return CoreBar(time: now - Int64((300 - i) * 900), open: o, high: max(o, c) + 3.0, low: min(o, c) - 3.0, close: c, volume: 120.0)
            }
        }
        do {
            let vis = try await LocalPineEngine.run(source: source, symbol: symbol, tf: timeframe, bars: bars)
            let id = editingId ?? ("pine-" + vis.title.lowercased().replacingOccurrences(of: " ", with: "-"))
            let entry = LocalPineEngine.SavedPineChartScript(
                id: id,
                title: vis.title,
                source: source,
                enabled: true,
                overlay: vis.overlay
            )
            if let idx = savedScripts.firstIndex(where: { $0.id == id }) ?? savedScripts.firstIndex(where: { $0.title.caseInsensitiveCompare(vis.title) == .orderedSame }) {
                savedScripts[idx] = entry
            } else {
                savedScripts.append(entry)
            }
            editingId = id
            LocalPineEngine.PineChartScriptStore.save(savedScripts)
            onApplyPlots?(vis.plots)
            notice = "Added \(vis.title) to chart (\(vis.overlay ? "overlay" : "pane"))"
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func toggleSavedScript(_ id: String) {
        if let idx = savedScripts.firstIndex(where: { $0.id == id }) {
            savedScripts[idx].enabled.toggle()
            LocalPineEngine.PineChartScriptStore.save(savedScripts)
        }
    }

    private func removeSavedScript(_ id: String) {
        savedScripts.removeAll { $0.id == id }
        LocalPineEngine.PineChartScriptStore.save(savedScripts)
    }
}
