import Charts
import DeskKit
import SwiftUI

/// Broker candles and native studies share the same timestamp and account scope.
struct ChartView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var scenePhase
    @State private var loadGeneration = UUID()
    /// The market on the chart. The Markets screen sets it too.
    @Binding private var display: String
    @State private var timeframe = "M15"
    @State private var bars: [CoreBar] = []
    @State private var loadedKey: LoadKey?
    @State private var loading = false
    @State private var error: String?

    @State private var overlay = "None"
    @State private var period = 20
    @State private var pane = "Volume"
    @State private var rsiPeriod = 14
    @State private var studies = LocalChartStudies.Result()
    @State private var studyKey: StudyKey?
    @State private var studyError: String?
    private struct StudyKey: Equatable {
        let load: LoadKey
        let bars: [CoreBar]
        let overlay: String
        let period: Int
        let pane: String
        let rsiPeriod: Int
    }
    private var requestedStudy: StudyKey {
        StudyKey(load: loadKey, bars: loadedKey == loadKey ? bars : [], overlay: overlay, period: period, pane: pane, rsiPeriod: rsiPeriod)
    }
    private var currentStudies: LocalChartStudies.Result { studyKey == requestedStudy ? studies : .init() }

    private static let timeframes = ["M1", "M5", "M15", "M30", "H1", "H4", "D1", "W1"]

    init(symbol: Binding<String>) { _display = symbol }

    private var displays: [String] {
        let offered = offeredMarkets
        return display.isEmpty || offered.contains(display) || !model.brand.symbols.isEmpty ? offered : [display] + offered
    }
    private var offeredMarkets: [String] { let live = model.state.map { Array($0.specs.keys).sorted().prefix(16) }.map(Array.init) ?? []; return model.brand.symbols.isEmpty ? (live.isEmpty ? ["XAUUSD", "BTCUSD", "EURUSD", "GBPUSD", "US500", "DXY"] : live) : model.brand.symbols }
    private var brokerSymbol: String { model.markets.broker(display) ?? display }
    private struct LoadKey: Equatable {
        let client: ObjectIdentifier?
        let login: Int64?
        let server: String?
        let symbol: String
        let timeframe: String
        let available: Bool
    }
    private var loadKey: LoadKey {
        LoadKey(client: model.client.map { ObjectIdentifier($0) }, login: model.state?.login,
                server: model.state?.server, symbol: brokerSymbol, timeframe: timeframe,
                available: model.connected && scenePhase == .active)
    }

    private var visibleBars: [CoreBar] { loadedKey == loadKey ? Array(bars.suffix(120)) : [] }

    var body: some View {
        VStack(spacing: 12) {
            ChoiceBar(options: displays.map { (value: $0, label: marketName($0)) }, selection: $display)
            ChoiceBar(options: Self.timeframes.map { (value: $0, label: $0) }, selection: $timeframe)

            studyControls
            TimelineView(.periodic(from: .now, by: 1)) { context in
                header(nowMs: Int64(context.date.timeIntervalSince1970 * 1000))
            }
            chart
            if !visibleBars.isEmpty, pane != "None" { studyPane }
            if let studyError { Text(studyError).font(.footnote).foregroundStyle(Theme.down) }
            if let error { Text(error).font(.footnote).foregroundStyle(Theme.down) }
        }
        .padding(16)
        .navigationTitle("Chart")
        .onAppear { if display.isEmpty { display = displays.first ?? "XAUUSD" } }
        .task(id: loadKey) { await load(loadKey) }
        .task(id: requestedStudy) { await calculateStudies(requestedStudy) }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { loadGeneration = UUID(); bars = []; loadedKey = nil; studies = .init(); studyKey = nil; loading = false }
        }
        .onDisappear { loadGeneration = UUID(); bars = []; loadedKey = nil; studies = .init(); studyKey = nil; loading = false }
    }

    @ViewBuilder private func header(nowMs: Int64) -> some View {
        let spec = model.state?.specs[brokerSymbol]
        let digits = spec?.digits ?? 2
        let quote = model.state?.quotes[brokerSymbol]
        HStack(alignment: .firstTextBaseline) {
            Text(display).font(.headline)
            Spacer()
            if let quote, model.connected, scenePhase == .active, quote.bid.isFinite, quote.ask.isFinite,
               quote.bid > 0, quote.ask >= quote.bid,
               TradeMath.fresh(nowMs: nowMs, quoteTimeMs: quote.timeMs, maximumAgeMs: 60_000) {
                Text("Bid \(Format.number(quote.bid, digits: digits))  Ask \(Format.number(quote.ask, digits: digits))")
                    .font(.subheadline).figures()
            } else if let last = visibleBars.last {
                Text("Last candle \(Format.number(last.close, digits: digits))").font(.subheadline).figures()
            }
        }
    }

    @ViewBuilder private var chart: some View {
        if visibleBars.isEmpty {
            ZStack {
                RoundedRectangle(cornerRadius: 16).stroke(Theme.outline)
                if loading { ProgressView() } else { Text("No bars for \(display)").foregroundStyle(Theme.textMuted) }
            }
            .frame(maxHeight: .infinity)
        } else {
            let low = visibleBars.map(\.low).min() ?? 0
            let high = visibleBars.map(\.high).max() ?? 1
            let pad = max((high - low) * 0.05, 1e-9)
            Chart {
                ForEach(visibleBars, id: \.time) { bar in
                    let date = Date(timeIntervalSince1970: TimeInterval(bar.time))
                    let rising: Bool = bar.close >= bar.open
                    let bottom: Double = min(bar.open, bar.close)
                    let top: Double = max(bar.open, bar.close)
                    // A doji still gets a visible body.
                    let bodyTop: Double = top > bottom ? top : top + pad * 0.02
                    RuleMark(x: .value("Time", date), yStart: .value("Low", bar.low), yEnd: .value("High", bar.high))
                        .lineStyle(StrokeStyle(lineWidth: 1))
                        .foregroundStyle(rising ? Theme.up : Theme.down)
                    RectangleMark(x: .value("Time", date), yStart: .value("Open", bottom), yEnd: .value("Close", bodyTop), width: .fixed(3))
                        .foregroundStyle(rising ? Theme.up : Theme.down)
                        .accessibilityLabel(rising ? "Up bar" : "Down bar")
                        .accessibilityValue("Open \(Format.number(bar.open)), close \(Format.number(bar.close))")
                }
                ForEach(Array(currentStudies.overlay.enumerated()), id: \.offset) { series in
                    ForEach(points(series.element)) { point in
                        LineMark(x: .value("Time", point.date), y: .value("Price", point.value), series: .value("Study", series.offset))
                            .foregroundStyle(series.offset == 0 ? Color.orange : Color.cyan)
                            .lineStyle(StrokeStyle(lineWidth: 1.5))
                    }
                }
            }
            .chartXScale(domain: timeDomain)
            .chartYScale(domain: priceDomain(low: low, high: high, pad: pad))
            .chartXAxis { AxisMarks(values: .automatic(desiredCount: 4)) }
            .chartYAxis { AxisMarks(position: .trailing, values: .automatic(desiredCount: 6)) }
            .frame(maxHeight: .infinity)
        }
    }

    private var studyControls: some View {
        HStack {
            Menu {
                Picker("Price overlay", selection: $overlay) {
                    ForEach(["None", "EMA", "SMA", "Bollinger"], id: \.self) { Text($0).tag($0) }
                }
                Picker("Overlay period", selection: $period) {
                    ForEach([5, 10, 14, 20, 50, 100, 200], id: \.self) { Text("\($0) bars").tag($0) }
                }
            } label: { Label(overlay == "None" ? "Price studies" : "\(overlay) \(period)", systemImage: "waveform.path") }
            .accessibilityLabel("Price overlay and period")
            Spacer()
            Menu {
                Picker("Lower pane", selection: $pane) {
                    ForEach(["None", "Volume", "RSI", "MACD"], id: \.self) { Text($0).tag($0) }
                }
                Picker("RSI period", selection: $rsiPeriod) {
                    ForEach([7, 14, 21], id: \.self) { Text("\($0) bars").tag($0) }
                }
            } label: { Label(pane == "None" ? "Lower pane" : pane, systemImage: "chart.bar") }
            .accessibilityLabel("Lower chart pane and RSI period")
        }
        .font(.subheadline)
    }

    private struct Point: Identifiable {
        let id: Int
        let date: Date
        let value: Double
    }
    private func points(_ values: [Double]) -> [Point] {
        zip(visibleBars.indices, values.suffix(visibleBars.count)).compactMap { index, value in
            guard value.isFinite else { return nil }
            return Point(id: index, date: Date(timeIntervalSince1970: TimeInterval(visibleBars[index].time)), value: value)
        }
    }
    private func priceDomain(low: Double, high: Double, pad: Double) -> ClosedRange<Double> {
        let values = currentStudies.overlay.flatMap { Array($0.suffix(visibleBars.count)) }.filter { $0.isFinite }
        return (min(low, values.min() ?? low) - pad)...(max(high, values.max() ?? high) + pad)
    }

    private var studyPane: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(pane == "Volume" ? "Broker volume" : pane == "RSI" ? "RSI \(rsiPeriod) · 30 / 70" : "MACD 12 / 26 / 9")
                .font(.caption).foregroundStyle(Theme.textMuted)
            Chart {
                if pane == "Volume" {
                    ForEach(visibleBars, id: \.time) { bar in
                        if bar.volume.isFinite && bar.volume >= 0 && bar.volume <= 1e100 {
                            BarMark(x: .value("Time", Date(timeIntervalSince1970: TimeInterval(bar.time))), y: .value("Broker volume", bar.volume))
                                .foregroundStyle(bar.close >= bar.open ? Theme.up : Theme.down)
                        }
                    }
                } else {
                    if pane == "RSI" {
                        RuleMark(y: .value("Oversold", 30)).foregroundStyle(Theme.textMuted).lineStyle(StrokeStyle(dash: [3]))
                        RuleMark(y: .value("Overbought", 70)).foregroundStyle(Theme.textMuted).lineStyle(StrokeStyle(dash: [3]))
                    } else { RuleMark(y: .value("Zero", 0)).foregroundStyle(Theme.textMuted) }
                    ForEach(Array(currentStudies.pane.enumerated()), id: \.offset) { series in
                        ForEach(points(series.element)) { point in
                            if pane == "MACD" && series.offset == 2 {
                                BarMark(x: .value("Time", point.date), y: .value("Histogram", point.value))
                                    .foregroundStyle(point.value >= 0 ? Theme.up : Theme.down)
                            } else {
                                LineMark(x: .value("Time", point.date), y: .value("Value", point.value), series: .value("Study", series.offset))
                                    .foregroundStyle(series.offset == 0 ? Color.orange : Color.cyan)
                                    .lineStyle(StrokeStyle(lineWidth: 1.5))
                            }
                        }
                    }
                }
            }
            .chartXScale(domain: timeDomain)
            .chartYScale(domain: paneDomain)
            .chartXAxis { AxisMarks(values: .automatic(desiredCount: 4)) }
            .chartYAxis { AxisMarks(position: .trailing, values: .automatic(desiredCount: 3)) }
            .frame(height: 110)
            .accessibilityLabel(pane + " chart")
        }
    }
    private var timeDomain: ClosedRange<Date> {
        let first = visibleBars.first?.time ?? 0
        let last = visibleBars.last?.time ?? first
        return Date(timeIntervalSince1970: TimeInterval(first))...Date(timeIntervalSince1970: TimeInterval(max(first + 1, last)))
    }
    private var paneDomain: ClosedRange<Double> {
        if pane == "RSI" { return 0...100 }
        let values = pane == "Volume" ? visibleBars.map(\.volume).filter { $0.isFinite && $0 >= 0 && $0 <= 1e100 } : currentStudies.pane.flatMap { Array($0.suffix(visibleBars.count)) }.filter { $0.isFinite }
        let low = min(0, values.min() ?? 0)
        let high = max(0, values.max() ?? 0)
        let pad = max((high - low) * 0.05, 1e-9)
        return (pane == "Volume" ? 0 : low - pad)...(high + pad)
    }
    @MainActor private func calculateStudies(_ requested: StudyKey) async {
        studyError = nil
        guard !requested.bars.isEmpty else { studies = .init(); studyKey = nil; return }
        do {
            let result = try await LocalChartStudies.calculate(closes: requested.bars.map(\.close), overlay: requested.overlay, period: requested.period, pane: requested.pane, rsiPeriod: requested.rsiPeriod)
            guard !Task.isCancelled, requested == requestedStudy else { return }
            studies = result
            studyKey = requested
        } catch {
            guard !Task.isCancelled, requested == requestedStudy else { return }
            studies = .init()
            studyKey = nil
            studyError = error.localizedDescription
        }
    }

    @MainActor private func load(_ requested: LoadKey) async {
        let generation = UUID()
        loadGeneration = generation
        bars = []; error = nil; loading = false
        guard !Task.isCancelled, requested == loadKey, requested.available, !display.isEmpty,
              let login = requested.login, login > 0,
              let server = requested.server, !server.isEmpty,
              let client = model.client else { return }
        loading = true
        defer { if loadGeneration == generation { loading = false } }
        do {
            let result = try await client.bars(symbol: requested.symbol, timeframe: requested.timeframe, count: 300)
            guard !Task.isCancelled, loadGeneration == generation, requested == loadKey,
                  model.client === client else { return }
            guard result.allSatisfy({
                $0.time >= 0 && $0.time <= 253_402_300_799 &&
                $0.open.isFinite && $0.high.isFinite && $0.low.isFinite && $0.close.isFinite &&
                abs($0.close) <= 1e100 && abs($0.high) <= 1e100 && abs($0.low) <= 1e100 && $0.high >= max($0.open, $0.close) && $0.low <= min($0.open, $0.close)
            }) else {
                throw NSError(domain: "GoldDesk.Chart", code: 1, userInfo: [NSLocalizedDescriptionKey: "The broker returned invalid candle prices"])
            }
            loadedKey = requested
            // Keep one candle per broker timestamp without shifting the study input.
            var unique: [Int64: CoreBar] = [:]
            for bar in result { unique[bar.time] = bar }
            bars = unique.values.sorted { $0.time < $1.time }
            error = nil
        } catch {
            guard !Task.isCancelled, loadGeneration == generation, requested == loadKey,
                  model.client === client else { return }
            bars = []
            self.error = model.describe(error)
        }
    }
}
