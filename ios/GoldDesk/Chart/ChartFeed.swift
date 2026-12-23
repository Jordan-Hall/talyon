import Combine
import DeskKit
import Foundation

/// One chart: its candles, its studies, where it is looking, and any order or
/// line being drawn on it. Nothing here sends an order.
@MainActor
final class ChartFeed: ObservableObject {
    struct Key: Equatable {
        var account: String
        /// The market by the name the account in use has for it.
        var symbol: String
        var timeframe: String
        /// Whether there is anything to ask for candles.
        var ready: Bool
    }

    /// What the engine's studies and the scripts are worked out from.
    struct Work: Equatable {
        var key: Key?
        var first: Int64
        var last: Int64
        var count: Int
        var style: ChartStyle
        var replaying: Bool
        var studies: [String]
        var settings: StudySettings
        var hidden: Set<String>
        var scripts: [ChartScript]
        var installed: [String]
    }

    /// The market's own candles.
    @Published private(set) var bars: [CoreBar] = []
    /// What is on the chart: those candles in the style that was chosen, up to
    /// where bar replay is. Every place and study is worked out on these.
    @Published private(set) var shown: [CoreBar] = []
    /// The market laid over this one.
    @Published private(set) var compared: [CoreBar] = []
    @Published var view = ChartViewport()
    @Published private(set) var own: [DrawnStudy] = []
    @Published private(set) var engine: [DrawnStudy] = []
    @Published private(set) var scripts: [DrawnStudy] = []
    @Published private(set) var loading = false
    @Published private(set) var problem: String?

    // What is being done on this chart.
    @Published var draft: OrderDraft?
    /// Buy or sell, while a press on the chart sets the price.
    @Published var placing: Bool?
    @Published var change: TradeLineChange?
    /// The study whose box shows its handles.
    @Published var selected: String?
    @Published var crosshair: CGPoint?
    /// Where the quick panel is open.
    @Published var tapped: CGPoint?
    /// The trade whose name was pressed.
    @Published var asked: ManagedTrade?
    @Published var note: String?
    @Published var sending = false
    @Published private(set) var replay: ChartReplay?

    // Drawings.
    /// The tool in hand, and the points pressed with it so far.
    @Published var tool: DrawingTool?
    @Published var points: [DrawingPoint] = []
    var magnet = Magnet.off
    /// The drawing that is chosen.
    @Published var picked: String?
    /// It, while it is dragged. It is saved once, when it is let go.
    @Published var moving: ChartMarking?
    @Published private(set) var history = DrawingHistory()
    /// The words of this drawing are being typed.
    @Published var wording: ChartMarking?

    private(set) var key: Key?
    private var comparing = ""
    private var older = true
    private var fetchingOlder = false

    var studies: [DrawnStudy] { own + engine + scripts }
    var seconds: Int64 { ChartMath.seconds(key?.timeframe ?? "M15") }

    // MARK: - candles

    func load(_ next: Key, model: AppModel, live: LiveChart) async {
        if next.account != key?.account || next.symbol != key?.symbol { putAway() }
        if next.symbol != key?.symbol { history = DrawingHistory() }
        // Leaving the app or losing the connection for a moment is still the same chart.
        let same = next.account == key?.account && next.symbol == key?.symbol && next.timeframe == key?.timeframe
        key = next
        loading = false
        if !same {
            bars = []; shown = []; compared = []; comparing = ""; own = []; engine = []; scripts = []
            replay = nil
            view.range = nil
            older = true
            problem = nil
        }
        guard next.ready, !next.symbol.isEmpty else { return }
        loading = bars.isEmpty
        do {
            let fresh = ChartMath.clean(try await model.bars(next.symbol, next.timeframe, count: 500))
            guard !Task.isCancelled, key == next else { return }
            if let first = bars.first?.time, let joined = ChartMath.joined(bars, fresh, seconds: seconds) {
                // Older candles that were scrolled back to stay, and so does the place on the chart.
                bars = joined
                replay?.grew(older: joined.prefix { $0.time < first }.count, to: joined.count)
            } else {
                // Too far apart to join: a replay of the old ones is over.
                bars = fresh
                shown = []
                replay = nil
            }
            problem = nil
        } catch {
            guard !Task.isCancelled, key == next else { return }
            problem = model.describe(error)
        }
        loading = false
        redraw(live)
    }

    /// The newest candles again, now and then: prices alone do not say how much was traded.
    func freshen(_ model: AppModel, _ live: LiveChart) async {
        guard let now = key, now.ready else { return }
        guard let last = bars.last else { await load(now, model: model, live: live); return }
        guard let tail = try? await model.bars(now.symbol, now.timeframe, count: 5), key == now, let first = tail.map(\.time).min() else { return }
        // Away for a while: a few candles would leave a gap.
        if first > last.time + seconds { await load(now, model: model, live: live); return }
        bars = ChartMath.clean(bars + tail)
        replay?.grew(older: 0, to: bars.count)
        redraw(live)
    }

    func tick(_ quote: CoreTick?, _ live: LiveChart) {
        guard let quote, !bars.isEmpty else { return }
        let next = ChartMath.live(bars, price: quote.bid, timeMs: quote.timeMs, seconds: seconds)
        guard next != bars else { return }
        bars = next
        replay?.grew(older: 0, to: next.count)
        redraw(live)
    }

    /// Older candles, once the left edge is close.
    func reachBack(_ model: AppModel, _ live: LiveChart) async {
        guard older, !fetchingOlder, let now = key, let first = bars.first, view.visible(shown.count).lowerBound < 30 else { return }
        fetchingOlder = true
        defer { fetchingOlder = false }
        guard let page = try? await model.bars(now.symbol, now.timeframe, count: 500, before: first.time), key == now, let oldest = bars.first?.time else { return }
        let more = ChartMath.clean(page).filter { $0.time < oldest }
        guard !more.isEmpty else { older = false; return }
        bars = more + bars
        replay?.grew(older: more.count, to: bars.count)
        redraw(live)
    }

    // MARK: - studies

    /// The candles up to where bar replay is.
    private var known: [CoreBar] { replay.map { Array(bars.prefix($0.cursor)) } ?? bars }

    func redraw(_ live: LiveChart) {
        let was = shown, next = live.style.drawn(known)
        if view.mode != live.scale { view.mode = live.scale; view.range = nil }
        if next != was {
            view = view.following(from: was, to: next)
            shown = next
            if was.first?.time != next.first?.time {
                engine = engine.map { $0.aligned(from: was, to: next) }
                scripts = scripts.map { $0.aligned(from: was, to: next) }
            }
        }
        own = OwnStudies.drawn(live, next)
    }

    /// The candles of the market laid over this one.
    func compare(_ model: AppModel, _ live: LiveChart) async {
        guard !live.compare.isEmpty, let now = key, now.ready else { compared = []; comparing = ""; return }
        let symbol = model.markets.broker(live.compare) ?? live.compare
        if symbol != comparing { compared = []; comparing = symbol }
        guard let list = try? await model.bars(symbol, now.timeframe, count: min(max(bars.count, 500), 1500)), key == now, comparing == symbol, !Task.isCancelled else { return }
        compared = ChartMath.clean(list)
    }

    // MARK: - bar replay

    func startReplay(_ live: LiveChart) {
        guard !sending else { return }
        guard let start = ChartReplay(bars.count) else { note = "There are too few candles to play back."; return }
        putAway()
        replay = start
        redraw(live)
        view.showLatest(shown.count)
        view.range = nil
    }
    func stopReplay(_ live: LiveChart) {
        replay = nil
        redraw(live)
        view.showLatest(shown.count)
    }
    /// The price is the last close on show.
    func playBack(_ live: LiveChart, _ edit: (inout ChartReplay, Double) -> Void) {
        guard var next = replay else { return }
        edit(&next, known.last?.close ?? 0)
        replay = next
        redraw(live)
    }

    // MARK: - drawings

    /// Puts these in place of the market's drawings, as one step to undo.
    func draw(_ desk: ChartDesk, _ edit: ([ChartMarking]) -> [ChartMarking]) {
        guard let symbol = key?.symbol else { return }
        let was = desk.live.drawn(on: symbol), now = Array(edit(was).suffix(LiveChart.mostDrawings))
        history.record(from: was, to: now)
        desk.change { $0.setDrawings(now, on: symbol) }
    }
    func put(_ drawing: ChartMarking, _ desk: ChartDesk) {
        draw(desk) { list in
            var out = list
            if let i = out.firstIndex(where: { $0.id == drawing.id }) { out[i] = drawing } else { out.append(drawing) }
            return out
        }
    }
    func undo(_ desk: ChartDesk, forward: Bool = false) {
        guard let symbol = key?.symbol else { return }
        let list = desk.live.drawn(on: symbol)
        guard let next = forward ? history.redo(list) : history.undo(list) else { return }
        desk.change { $0.setDrawings(next, on: symbol) }
        if let picked, !next.contains(where: { $0.id == picked }) { self.picked = nil }
    }
    func erase(_ desk: ChartDesk) {
        guard let id = picked else { return }
        picked = nil; moving = nil
        draw(desk) { $0.filter { $0.id != id } }
    }

    func take(_ next: DrawingTool, _ desk: ChartDesk) {
        guard !sending else { return }
        putAway()
        tool = next
        // A drawing that cannot be seen would look lost.
        if !desk.live.shows(.drawings) { desk.change { $0.off.remove(.drawings) } }
    }
    /// One more point. The last one finishes the drawing and leaves it chosen.
    func press(_ point: DrawingPoint, _ desk: ChartDesk) {
        guard let tool else { return }
        points.append(point)
        if points.count >= tool.points { finish(desk) }
    }
    func finish(_ desk: ChartDesk) {
        guard let tool, tool != .path || points.count > 1 else { return }
        let drawing = ChartMarking(tool: tool, points: points, color: desk.ink)
        self.tool = nil; points = []; crosshair = nil
        // Words are typed first: an empty one is not kept.
        if tool == .text { wording = drawing; return }
        put(drawing, desk)
        picked = drawing.id
    }

    func work(_ live: LiveChart, _ installed: [ChartDesk.Installed]) -> Work {
        Work(key: key, first: shown.first?.time ?? 0, last: shown.last?.time ?? 0, count: shown.count, style: live.style, replaying: replay != nil, studies: live.studies, settings: live.settings, hidden: live.hidden,
             scripts: live.scripts, installed: installed.map { "\($0.id) \((try? RawJSON.data($0.inputs)).map { String(decoding: $0, as: UTF8.self) } ?? "")" })
    }

    /// The engine's studies and every script. One that fails says why and leaves the others.
    func calculate(_ live: LiveChart, desk: ChartDesk) async {
        guard let now = key, shown.count > 1 else { return }
        // Scripts run on the market's own candles, studies on the ones that are drawn.
        let candles = shown, whole = known, timeframe = now.timeframe, symbol = now.symbol
        // Older candles can arrive while this is worked out.
        func placed(_ s: DrawnStudy) -> DrawnStudy { s.aligned(from: candles, to: shown) }
        var studies: [DrawnStudy] = []
        for id in live.studies where live.draws(id) {
            guard let item = desk.catalogue.first(where: { $0.id == id }) else { continue }
            let study: DrawnStudy
            do { study = try await LocalPineEngine.study(item, live.settings, bars: candles) } catch {
                study = DrawnStudy(id: id, title: item.name, overlay: item.overlay, problem: error.localizedDescription)
            }
            studies.append(study)
        }
        guard !Task.isCancelled, key == now else { return }
        engine = studies.map(placed)

        var drawn: [DrawnStudy] = []
        for script in live.scripts where script.enabled && live.draws("script:\(script.id)") {
            let id = "script:\(script.id)"
            do {
                let chart = try await LocalPineEngine.chart(source: script.source, symbol: symbol, tf: timeframe, bars: whole, inputs: script.inputs)
                drawn.append(ScriptDrawing.read(chart, id: id, title: script.title, bars: candles))
            } catch { drawn.append(DrawnStudy(id: id, title: script.title, overlay: script.overlay, problem: error.localizedDescription)) }
        }
        if let client = desk.hub?.client {
            for script in desk.installed where live.draws("script:\(script.id)") {
                let id = "script:\(script.id)"
                if replay != nil {
                    // The brand's server would be asked again for every candle.
                    drawn.append(DrawnStudy(id: id, title: script.title, overlay: true, problem: "Not drawn during bar replay."))
                    continue
                }
                do {
                    let chart = try await client.runInstalledScript(script.number, symbol: symbol, timeframe: timeframe, bars: whole, inputs: script.inputs)
                    drawn.append(ScriptDrawing.read(chart, id: id, title: script.title, bars: candles))
                } catch {
                    if Task.isCancelled { return }
                    drawn.append(DrawnStudy(id: id, title: script.title, overlay: true, problem: ConnectionWords.of(error)))
                }
            }
        }
        guard !Task.isCancelled, key == now else { return }
        scripts = drawn.map(placed)
    }

    /// Takes away anything half drawn: another market or account must never get it.
    func putAway() {
        draft = nil; placing = nil; change = nil; selected = nil; crosshair = nil; tapped = nil; asked = nil
        tool = nil; points = []; picked = nil; moving = nil; wording = nil
    }

    var isBusy: Bool { draft != nil || placing != nil || change != nil || tool != nil || picked != nil || replay != nil }
}
