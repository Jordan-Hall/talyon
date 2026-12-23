import DeskKit
import SwiftUI

/// A closed trade on the chart at the time, played back one candle at a time.
/// The chart takes the room there is, and the controls never scroll away.
/// Read only: nothing here can place, change or close an order.
struct TradeReviewView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    var trade: ClosedTrade
    var deals: [CoreDeal]
    /// The journal's entry, for a trade this device has no deals for.
    var entry: JournalEntry?

    @State private var review: TradeReview?
    @State private var frame = ""
    @State private var window: ReviewWindow?
    @State private var bars: [CoreBar] = []
    @State private var replay: ReviewReplay?
    @State private var problem: String?
    @State private var width = 90
    @State private var averages = false
    @State private var vwap = false
    @State private var lessonOpen = false
    @State private var legend = false
    /// The engine's marks for this trade, once they are worked out.
    @State private var study: ReviewStructure?
    @State private var studyNote: String?
    @State private var swings = false
    @State private var blocks = false
    @State private var breaks = false
    /// What just came in, said for a moment.
    @State private var caption: ReviewFocus?

    init(trade: ClosedTrade, deals: [CoreDeal], entry: JournalEntry? = nil) { self.trade = trade; self.deals = deals; self.entry = entry }

    private var digits: Int { model.state?.specs[trade.symbol]?.digits ?? PriceDigits.of(trade.entry) }
    /// The entry and exit candles, when they are among those loaded.
    private var entryAt: Int? { review.flatMap { r in window.flatMap { ReviewWindow.candle(bars, r.openTime, $0.seconds) } } }
    private var exitAt: Int? { review.flatMap { r in r.exit == nil ? nil : window.flatMap { ReviewWindow.candle(bars, r.closeTime, $0.seconds) } } }

    var body: some View {
        VStack(spacing: Theme.Space.xs) {
            head
            if let review, let replay, let window, problem == nil {
                page(review, replay, window)
            } else {
                Spacer(minLength: 0)
                if let problem {
                    ProblemLine(problem)
                    if !frame.isEmpty {
                        WideButton("Try again") { Task { await load() } }
                        framePicker
                    }
                } else { ProgressView("Reading the prices\u{2026}") }
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.vertical, Theme.Space.s)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background)
        .sheetRoom(width: 900, height: 760)
        .alert("What the marks mean", isPresented: $legend) { Button("Got it", role: .cancel) {} } message: { Text(ReviewStep.legend) }
        .task { await start() }
        .task(id: frame) { if !frame.isEmpty { await load() } }
        .onChange(of: replay?.shown) { was, now in
            guard let was, let now else { caption = nil; return }
            if let new = study?.arrived(from: was, to: now) { caption = new } else if now != was + 1 { caption = nil }
        }
        .task(id: caption) {
            guard caption != nil else { return }
            try? await Task.sleep(nanoseconds: UInt64(max(0.9, 2.6 / Double(max(1, (replay?.speed ?? 1) / 2))) * 1_000_000_000))
            if !Task.isCancelled { caption = nil }
        }
        .task(id: Playing(on: replay?.playing == true, speed: replay?.speed ?? 1)) {
            while !Task.isCancelled, let now = replay, now.playing {
                try? await Task.sleep(nanoseconds: UInt64(now.pause * 1_000_000_000))
                if !Task.isCancelled { replay?.tick() }
            }
        }
    }

    private struct Playing: Equatable { var on: Bool, speed: Int }

    private func start() async {
        guard review == nil else { return }
        guard var found = TradeReview.from(deals) ?? entry?.review else {
            problem = "This trade\u{2019}s start is not in the broker\u{2019}s history."
            return
        }
        // The channel's message is marked too when the engine still has it.
        if !deals.isEmpty, !model.onPaper, let client = model.client, let history = try? await client.signalHistory(),
           let time = TradeReview.signalTime(trade.openComment, history), let again = TradeReview.from(deals, signalTime: time) { found = again }
        guard !Task.isCancelled else { return }
        review = found
        frame = ReviewWindow.usual(found.openTime, found.closeTime)
    }

    private var head: some View {
        let held = HeldWords.between(trade.openTime, trade.closeTime)
        return HStack(spacing: Theme.Space.s) {
            icon("xmark", "Close the replay") { dismiss() }
            VStack(alignment: .leading, spacing: 0) {
                Text("\(Format.directionTag(trade.side)) \(marketName(model.markets.label(trade.symbol)))").textRole(.titleM)
                Text([trade.volume > 0 ? "\(Format.volume(trade.volume)) lots" : "", "\(price(trade.entry)) \u{2192} \(price(trade.exit))"].filter { !$0.isEmpty }.joined(separator: ", "))
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .lineLimit(1)
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 0) {
                MoneyText(value: trade.net, currency: entry == nil || !deals.isEmpty ? model.state?.currency ?? "" : "", role: .titleM)
                if !held.isEmpty { Text(held).textRole(.bodyS).foregroundStyle(Theme.textMuted).accessibilityLabel("Held \(held)") }
            }
            Menu {
                Toggle("Averages, 20 and 50", isOn: $averages)
                Toggle("Day\u{2019}s average price", isOn: $vwap)
                Toggle("Swing highs and lows", isOn: $swings)
                Toggle("Order blocks", isOn: $blocks)
                Toggle("Every BOS and CHoCH", isOn: $breaks)
                Picker("Candles shown", selection: $width) {
                    Text("Close up").tag(45)
                    Text("Usual").tag(90)
                    Text("Wide").tag(200)
                }
                Divider()
                Button("What the marks mean") { legend = true }
            } label: { Image(systemName: "square.3.layers.3d").frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle()) }
                .buttonStyle(.borderless).fixedSize().accessibilityLabel("What to show").help("What to show")
        }
    }

    private func price(_ v: Double) -> String { v > 0 ? Format.price(v, digits: digits) : "not known" }

    @ViewBuilder private func page(_ r: TradeReview, _ play: ReviewReplay, _ window: ReviewWindow) -> some View {
        let entry = entryAt, exit = exitAt
        let place = ReviewStep.words(play.shown, entry: entry, exit: exit)
        chart(r, play, window, place)
        Text(when(play.shown) + place)
            .textRole(.bodyS).figures().lineLimit(1).foregroundStyle(Theme.textMuted).frame(maxWidth: .infinity, alignment: .leading)
        ReviewScrub(shown: play.shown, total: play.total, entry: entry, exit: exit) { replay?.go($0) }
        if let entry { steps(entry, exit, play) }
        controls(play)
        if let lesson = lessonNow(r, play) { lessonLine(lesson) }
        notes(window)
    }

    private func chart(_ r: TradeReview, _ play: ReviewReplay, _ window: ReviewWindow, _ place: String) -> some View {
        let first = max(0, play.shown - width), known = entryAt.map { play.shown > $0 } ?? play.finished
        return BarsChart(bars: Array(bars[first..<play.shown]), digits: digits, levels: known ? levels(r) : [], marks: marks(r, window, from: first, to: play.shown),
                         lines: lines(first, play.shown), spans: spans(first, play.shown), zones: zones(first, play.shown),
                         words: "Replay, candle \(play.shown) of \(play.total). \(place)")
            .frame(maxWidth: .infinity, minHeight: 120, maxHeight: .infinity)
            .overlay(alignment: .top) {
                if let caption {
                    Text(caption.caption).textRole(.labelL).lineLimit(1).minimumScaleFactor(0.7)
                        .padding(.horizontal, Theme.Space.m).padding(.vertical, 6)
                        .background(Capsule().fill(Theme.surfaceRaised))
                        .padding(Theme.Space.xs)
                        .allowsHitTesting(false)
                }
            }
    }

    @ViewBuilder private func notes(_ window: ReviewWindow) -> some View {
        if let studyNote { Text(studyNote).textRole(.bodyS).foregroundStyle(Theme.textMuted).frame(maxWidth: .infinity, alignment: .leading) }
        if window.cut { ProblemLine("This trade is too long for \(frame), so its start is cut off. Choose a longer timeframe.") }
    }

    /// "23 Dec 14:05, " for the last candle on show.
    private func when(_ shown: Int) -> String {
        guard bars.indices.contains(shown - 1) else { return "" }
        return DayWords.when(bars[shown - 1].time * 1000) + ", "
    }

    /// What the trade teaches, once it is over and nothing is playing.
    private func lessonNow(_ r: TradeReview, _ play: ReviewReplay) -> ReviewLesson? {
        guard !play.playing, let entry = entryAt, ReviewStep.at(play.shown, entry: entry, exit: exitAt) >= .exit else { return nil }
        return ReviewLesson.work(bars, r, entry: entry, exit: exitAt, events: study?.events ?? [])
    }

    private func steps(_ entry: Int, _ exit: Int?, _ play: ReviewReplay) -> some View {
        let now = ReviewStep.at(play.shown, entry: entry, exit: exit)
        return HStack(spacing: Theme.Space.xs) {
            ForEach(ReviewStep.parts(entry: entry, exit: exit, total: play.total)) { step in
                Button { replay?.go(step.shown(entry: entry, exit: exit, total: play.total)) } label: {
                    Text(step.label).textRole(.labelL).underline(step == now).fontWeight(step == now ? .bold : .regular)
                        .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                        .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(step == now ? Theme.surfaceRaised : Color.clear))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(step == now ? .isSelected : [])
            }
        }
    }

    private func controls(_ play: ReviewReplay) -> some View {
        HStack(spacing: 0) {
            icon("backward.end", "Back to before the trade") { replay?.restart() }
            icon("chevron.left", "One candle back") { replay?.step(-1) }
            icon(play.playing ? "pause.fill" : "play.fill", play.playing ? "Pause" : "Play") { replay?.toggle() }
            icon("chevron.right", "One candle on") { replay?.step(1) }
            Spacer(minLength: 0)
            Picker("Speed", selection: Binding(get: { play.speed }, set: { replay?.speed = $0 })) {
                ForEach(ReviewReplay.speeds, id: \.self) { Text("\($0)x").tag($0) }
            }
            .labelsHidden().pickerStyle(.menu).fixedSize()
            framePicker
        }
    }

    private var framePicker: some View {
        Picker("Timeframe", selection: $frame) { ForEach(ReviewWindow.frames.map(\.name), id: \.self) { Text($0).tag($0) } }
            .labelsHidden().pickerStyle(.menu).fixedSize()
    }

    /// One line once the trade is over, and the rest of it when asked.
    private func lessonLine(_ lesson: ReviewLesson) -> some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            Button { lessonOpen.toggle() } label: {
                HStack(alignment: .top) {
                    Text(lesson.words).textRole(.bodyS).lineLimit(lessonOpen ? nil : 2).fixedSize(horizontal: false, vertical: lessonOpen)
                    Spacer(minLength: 0)
                    Image(systemName: lessonOpen ? "chevron.down" : "chevron.up")
                }
                .frame(minHeight: Theme.minTap)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(lessonOpen ? "Open" : "Closed")
            if lessonOpen { lessonRest(lesson) }
        }
        .padding(.horizontal, Theme.Space.m)
        .padding(.bottom, lessonOpen ? Theme.Space.s : 0)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.surface))
    }

    @ViewBuilder private func lessonRest(_ lesson: ReviewLesson) -> some View {
        HStack {
            Metric(label: "Went against you", value: Format.number(lesson.against, digits: lesson.decimals))
            Metric(label: "Best move", value: Format.number(lesson.inFavour, digits: lesson.decimals))
            Metric(label: "You kept", value: "\(Int(lesson.kept.rounded()))%")
        }
        if lesson.carriedOn > 0 { KeyValueRow(key: "Carried on after your exit", value: Format.number(lesson.carriedOn, digits: lesson.decimals)) }
        if !lesson.missed.isEmpty {
            Text("Other set-ups in this window").textRole(.labelL)
            ForEach(lesson.missed) { m in
                HStack {
                    Text("\(m.label), ran \(String(format: "%.\(digits)f", m.ran))").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    Spacer(minLength: 0)
                    Button("Show") { lessonOpen = false; replay?.go(m.index + 1) }.frame(minWidth: Theme.minTap, minHeight: Theme.minTap)
                }
            }
        }
    }

    private func icon(_ name: String, _ words: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: name).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle()) }
            .buttonStyle(.borderless).accessibilityLabel(words).help(words)
    }

    private func levels(_ r: TradeReview) -> [BarsChart.Level] {
        [BarsChart.Level(price: r.entry, label: "Entry", color: Theme.text)]
            + (r.stop.map { [BarsChart.Level(price: $0, label: "Stop", color: Theme.down, dashed: true)] } ?? [])
            + r.targets.map { BarsChart.Level(price: $0, label: "Target", color: Theme.up, dashed: true) }
    }

    private func marks(_ r: TradeReview, _ window: ReviewWindow, from: Int, to: Int) -> [BarsChart.Mark] {
        r.marks.compactMap { m in
            guard let at = ReviewWindow.candle(bars, m.time, window.seconds), at >= from, at < to else { return nil }
            let b = bars[at], opens = m.kind == .entry
            let shape: BarsChart.Mark.Shape = m.kind == .signal ? .dot : opens == r.isBuy ? .up : .down
            let price = m.price ?? (r.isBuy ? b.low : b.high)
            return BarsChart.Mark(index: at - from, price: price, shape: shape, label: m.kind.label, color: m.kind == .signal ? Theme.accent : shape == .up ? Theme.up : Theme.down)
        }
    }

    /// The marks that explain the trade first, so their words win the room, then what was switched on.
    private func spans(_ from: Int, _ to: Int) -> [BarsChart.Span] {
        guard let study else { return [] }
        var out: [BarsChart.Span] = study.marks(to).map { span($0, from: from, to: to) }
        for e in study.known(to) where e.knownAt >= from {
            if e.isBreak, breaks {
                out.append(BarsChart.Span(from: e.index - from, to: e.knownAt - from, price: e.price, label: e.label, color: (e.bullish ? Theme.up : Theme.down).opacity(0.6),
                                          dashed: true, above: e.bullish, middle: true))
            } else if swings, e.kind == "swing_high" || e.kind == "swing_low", e.index >= from {
                out.append(BarsChart.Span(from: e.index - from, to: e.index - from, price: e.price, label: e.label, color: Theme.textMuted, above: e.kind == "swing_high", middle: true))
            }
        }
        return out
    }

    private func span(_ mark: ShownFocus, from: Int, to: Int) -> BarsChart.Span {
        let f = mark.focus, ends: Int?
        if f.isBreak || f.kind == "sweep" { ends = f.knownAt - from } else { ends = f.until.flatMap { $0 < to ? $0 - from : nil } }
        let color: Color = f.isBreak ? (f.bullish ? Theme.up : Theme.down) : f.kind == "liquidity" || f.kind == "sweep" ? Theme.accent : Theme.textMuted
        let above: Bool = f.isBreak ? f.bullish : f.kind == "resistance" || (f.kind != "support" && !f.bullish)
        return BarsChart.Span(from: f.index - from, to: ends, price: f.price, label: f.label, color: color,
                              dashed: f.kind == "bos" || f.kind == "liquidity" || f.kind == "sweep", faded: mark.taken, ring: f.kind == "sweep", above: above, middle: f.isBreak)
    }

    private func zones(_ from: Int, _ to: Int) -> [BarsChart.Zone] {
        guard blocks, let study else { return [] }
        return study.known(to).filter { $0.kind == "order_block" }.map { e in
            BarsChart.Zone(from: e.index - from, top: e.price, bottom: e.bottom, label: e.label, color: e.bullish ? Theme.up : Theme.down)
        }
    }

    private func lines(_ from: Int, _ to: Int) -> [(values: [Double], color: Color)] {
        var out: [(values: [Double], color: Color)] = []
        if averages {
            out.append((values: Array(ReviewLines.ema(bars, 20)[from..<to]), color: Theme.accent))
            out.append((values: Array(ReviewLines.ema(bars, 50)[from..<to]), color: Theme.caution))
        }
        if vwap { out.append((values: Array(ReviewLines.vwap(bars)[from..<to]), color: Theme.textMuted)) }
        return out
    }

    private func load() async {
        guard let review else { return }
        let asked = frame, w = ReviewWindow(asked, open: review.openTime, close: review.closeTime)
        replay = nil; problem = nil; study = nil; studyNote = nil; caption = nil
        do {
            let got = ReviewWindow.tidy(try await model.bars(trade.symbol, asked, count: w.count, before: w.before))
            guard asked == frame, !Task.isCancelled else { return }
            guard got.count > 1 else { problem = "The broker has no \(asked) prices for this time. Try a longer timeframe."; return }
            bars = got; window = w; replay = ReviewReplay(got, from: w.replayFrom)
            await readStructure(got, w, review, asked)
        } catch {
            guard asked == frame, !Task.isCancelled else { return }
            problem = model.describe(error)
        }
    }

    /// The trade is on show already; the engine's marks join it when they are ready.
    private func readStructure(_ got: [CoreBar], _ w: ReviewWindow, _ r: TradeReview, _ asked: String) async {
        guard let entry = ReviewWindow.candle(got, r.openTime, w.seconds) else {
            studyNote = "The entry is outside these candles, so the trade\u{2019}s key levels are not shown."
            return
        }
        let exit = r.exit == nil ? nil : ReviewWindow.candle(got, r.closeTime, w.seconds)
        do {
            let found = try await LocalReview.structure(got, buy: r.isBuy, entryIndex: entry, exitIndex: exit, entry: r.entry, digits: digits)
            if asked == frame, !Task.isCancelled { study = found }
        } catch {
            if asked == frame, !Task.isCancelled { studyNote = "The trade\u{2019}s key levels could not be read: \(error.localizedDescription)." }
        }
    }
}

/// Drag or press anywhere to move through the replay. The two ticks are the entry and the exit.
private struct ReviewScrub: View {
    var shown: Int
    var total: Int
    var entry: Int?
    var exit: Int?
    var go: (Int) -> Void

    var body: some View {
        GeometryReader { box in
            let wide = max(1, box.size.width), all = CGFloat(max(1, total))
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.outline).frame(height: 4)
                Capsule().fill(Theme.accent).frame(width: wide * CGFloat(shown) / all, height: 4)
                ForEach(Array(Set([entry, exit].compactMap { $0 })).sorted(), id: \.self) { at in
                    Rectangle().fill(Theme.text).frame(width: 2, height: 16).offset(x: wide * CGFloat(at + 1) / all - 1)
                }
                Circle().fill(Theme.accent).frame(width: 18, height: 18).offset(x: min(wide - 18, max(0, wide * CGFloat(shown) / all - 9)))
            }
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { go(Int((min(1, max(0, $0.location.x / wide)) * all).rounded())) })
        }
        .frame(height: 32)
        .accessibilityElement()
        .accessibilityLabel("Where the replay is")
        .accessibilityValue("Candle \(shown) of \(total)")
        .accessibilityAdjustableAction { way in
            switch way {
            case .increment: go(shown + 1)
            case .decrement: go(shown - 1)
            @unknown default: break
            }
        }
    }
}
