import DeskKit
import SwiftUI

/// How Buy and Sell are set up, for each market. Kept on this device.
enum QuickOrders {
    private static func key(_ symbol: String) -> String { "quickOrder:\(symbol)" }
    static func read(_ symbol: String) -> QuickOrder {
        UserDefaults.standard.data(forKey: key(symbol)).flatMap { try? JSONDecoder().decode(QuickOrder.self, from: $0) } ?? QuickOrder()
    }
    static func keep(_ order: QuickOrder, _ symbol: String) {
        UserDefaults.standard.set(try? JSONEncoder().encode(order), forKey: key(symbol))
        NotificationCenter.default.post(name: changed, object: nil)
    }
    static let changed = Notification.Name("quickOrderChanged")
}

/// Size, stop and target for Buy and Sell on one market. A stop or target is
/// only ever added when it is turned on here and a distance is typed.
struct QuickOrderSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var symbol: String
    @State private var now = QuickOrder()
    @State private var lots = ""
    @State private var stop = ""
    @State private var target = ""
    @State private var percent = ""
    @State private var cash = ""

    init(symbol: String) { self.symbol = symbol }

    private var spec: CoreSpec? { model.state?.specs[symbol] }

    /// What is typed. An empty box is no distance, never 0.
    private var typed: QuickOrder {
        var q = now
        q.stop = number(stop); q.target = number(target); q.percent = number(percent); q.cash = number(cash)
        return q
    }
    private func number(_ text: String) -> Double? {
        text.trimmingCharacters(in: .whitespaces).isEmpty ? nil : TypedNumber.read(text) ?? -1
    }
    private var problem: String? {
        if symbol.isEmpty { return "Choose a market first." }
        if let why = typed.problem { return why }
        guard now.size == .lots else { return nil }
        guard let n = number(lots), n > 0 else { return "Type a size in lots." }
        if let spec, abs(ChartOrder.brokerLots(n, spec) - n) >= 1e-8 {
            return "Your broker takes \(Format.volume(spec.volumeMin)) to \(Format.volume(spec.volumeMax)) lots, in steps of \(Format.volume(spec.volumeStep))."
        }
        return nil
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    Card("Size", note: "What Buy and Sell use on \(marketName(model.markets.label(symbol))).") {
                        ChoiceList(options: QuickOrder.Size.allCases.map { (value: $0, label: $0.label) }, selection: $now.size)
                        switch now.size {
                        case .lots: box("Lots", $lots)
                        case .percent: box("Percent of equity to risk", $percent)
                        case .cash: box("Cash to risk", $cash)
                        }
                    }
                    Card("Stop and target", note: "Off unless you want them on every order from Buy and Sell. They also work with 1-click.") {
                        SwitchRow("Add a stop or target", isOn: $now.protect)
                        if now.protect {
                            ChoiceBar(options: [(value: true, label: "Pips"), (value: false, label: "Price")], selection: $now.inPips)
                            box("Stop distance, \(now.unit). Empty for none", $stop)
                            box("Target distance, \(now.unit). Empty for none", $target)
                            if now.inPips, let spec { Text("One pip here is \(Format.volume(spec.pipSize)).").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                        }
                    }
                    if let problem { ProblemLine(problem) }
                    WideButton("Save", .main) { save() }.disabled(problem != nil)
                }
                .padding(Theme.Space.l)
            }
            .hidesKeyboardOnScroll()
            .background(Theme.background)
            .navigationTitle("Size, stop and target")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .onAppear {
            now = QuickOrders.read(symbol)
            lots = Format.volume(ChartLots.read(symbol, spec))
            stop = words(now.stop); target = words(now.target); percent = words(now.percent); cash = words(now.cash)
        }
    }

    private func words(_ n: Double?) -> String { n.map { Format.volume($0) } ?? "" }

    private func box(_ label: String, _ text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(label).textRole(.bodyM)
            TextField(label, text: text).keys(.decimal).fieldBox().accessibilityLabel(label)
        }
    }

    private func save() {
        guard problem == nil else { return }
        if now.size == .lots, let n = number(lots) { ChartLots.keep(n, symbol) }
        QuickOrders.keep(typed, symbol)
        dismiss()
    }
}

/// The engine's saved ways to size an order, for the order being drawn.
struct PresetMenu: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var feed: ChartFeed
    @State private var presets: [TradePreset] = []

    init(feed: ChartFeed) { self.feed = feed }

    var body: some View {
        Group {
            // The presets are the MT5 account's own.
            if !presets.isEmpty, !model.onPaper {
                Menu {
                    ForEach(presets) { p in Button(p.name) { use(p) } }
                } label: { Text("Presets \u{25BE}").textRole(.labelL).frame(minHeight: Theme.minTap) }
                    .buttonStyle(.plain).foregroundStyle(Theme.accent).fixedSize()
                    .accessibilityHint("Sets the size, and the target when there is a stop")
            }
        }
        .task(id: model.client != nil) { presets = (try? await model.client?.tradePresets()) ?? [] }
    }

    private func use(_ p: TradePreset) {
        guard let draft = feed.draft, let state = model.state, let spec = state.specs[draft.symbol] else { return }
        switch p.applied(to: draft, equity: state.equity, balance: state.balance, spec: spec) {
        case let .success(next): feed.draft = next; feed.note = nil
        case let .failure(why): feed.note = "\(p.name): \(why.message)"
        }
    }
}
