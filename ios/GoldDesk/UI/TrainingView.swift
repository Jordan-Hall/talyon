import AVFoundation
import DeskKit
import SwiftUI

/// The course: lessons, quizzes, chart drills, a Pine exercise and the calculators.
@MainActor
final class TrainingDesk: ObservableObject {
    @Published private(set) var course: TrainingCourse?
    @Published private(set) var coach: CoachReport?
    @Published var problem: String?
    @Published private(set) var busy = false

    var state: TrainingState? { course?.state }
    var cleared: Bool { state?.gate == .cleared }

    func load(_ hub: HubModel) async {
        guard let client = hub.client else { problem = "Set the brand\u{2019}s server first, under Your sign-in."; return }
        do {
            course = try await hub.signedIn ? client.training() : client.publicTraining()
            problem = nil
        } catch { problem = HubWords.problem(error, brand: hub.brandName); return }
        // What your trades say is extra: the course stays if it cannot be read.
        coach = hub.signedIn ? try? await client.trainingCoach() : nil
    }

    /// One thing sent at a time; the new state shows once the server has it.
    @discardableResult
    func send(_ hub: HubModel, _ work: (HubClient) async throws -> TrainingState) async -> Bool {
        guard !busy, let client = hub.client else { return false }
        busy = true
        defer { busy = false }
        do {
            let next = try await work(client)
            course?.state = next
            problem = nil
            return true
        } catch {
            problem = HubWords.problem(error, brand: hub.brandName)
            return false
        }
    }

    func pass(_ hub: HubModel, _ gate: TrainingGate) async {
        await send(hub) { client in
            let reply = try await client.trainingGate(gate)
            if !reply.support.isEmpty { self.course?.support = reply.support }
            guard let state = reply.state else { throw ConnectionProblem("The answer could not be read. Try again.") }
            return state
        }
    }
}

struct TrainingView: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @StateObject private var desk = TrainingDesk()
    @State private var tab = Tab.course
    @State private var opened: String?
    @State private var drill = TrainingDrill.all[0].id

    private enum Tab: String, CaseIterable { case course = "Course", drills = "Drills", pine = "Pine", tools = "Calculators" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                ChoiceBar(options: Tab.allCases.map { (value: $0, label: $0.rawValue) }, selection: $tab)
                if let problem = desk.problem { ProblemLine(problem) }
                switch tab {
                case .course: course
                case .drills: DrillsView(desk: desk, chosen: $drill)
                case .pine: PineLab(desk: desk)
                case .tools: TrainingTools()
                }
                Text("Education only. It is not financial advice, and trading can lose all you put in.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hidesKeyboardOnScroll()
        .background(Theme.background)
        .refreshable { await desk.load(hub) }
        .task(id: "\(hub.signedIn)|\(hub.email)") { await desk.load(hub) }
        .navigationDestination(item: $opened) { id in
            Group {
                if let track = desk.course?.tracks.first(where: { $0.id == id }) { TrackPage(desk: desk, track: track, launch: { launch($0); opened = nil }) }
            }
            .smallTitle()
        }
    }

    private func launch(_ id: String) {
        if id.hasPrefix("pine:") { tab = .pine } else {
            if TrainingDrill.all.contains(where: { $0.id == id }) { drill = id }
            tab = .drills
        }
    }

    @ViewBuilder private var course: some View {
        if let course = desk.course {
            if let state = course.state {
                Card("Your progress") {
                    HStack { Metric(label: "Ready", value: "\(state.readiness)%"); Metric(label: "Days in a row", value: "\(state.streak)"); Metric(label: "Certificates", value: "\(state.certificates.count)") }
                    ForEach(state.certificates) { c in
                        Text("\(c.title)\(c.holder.isEmpty ? "" : ", awarded to \(c.holder)"). Number \(c.id)").textRole(.bodyM)
                    }
                }
                if state.gate != .cleared { GateCard(desk: desk, state: state, support: course.support) }
                if let coach = desk.coach, !coach.tips.isEmpty { tips(coach) }
            } else {
                Card("Keep your progress", note: "Lessons and calculators are open to everyone. Sign in to mark lessons as done, take the quizzes and earn the certificate.") {
                    WideButton("Sign in", .main) { router.open(.profile) }
                }
            }
            ForEach(course.tracks) { track in
                Button { opened = track.id } label: { TrackRow(track: track, state: course.state) }.buttonStyle(.plain)
            }
            WideButton("Practise on a paper account") { router.open(.accounts) }
        } else if desk.problem == nil { ProgressView("Reading the course\u{2026}") }
    }

    private func tips(_ coach: CoachReport) -> some View {
        Card("What to work on", note: "From your \(coach.trades) closed \(coach.trades == 1 ? "trade" : "trades") in the journal.") {
            ForEach(coach.tips) { tip in
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text((tip.severity == "high" ? "First: " : "") + tip.title).textRole(.titleS)
                    Text(tip.detail).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                    HStack(spacing: Theme.Space.s) {
                        if desk.course?.tracks.contains(where: { $0.id == tip.track }) == true { WideButton("Open the lessons") { opened = tip.track } }
                        if !tip.drill.isEmpty { WideButton("Practise it") { launch(tip.drill) } }
                    }
                }
            }
            WideButton("Open your results") { router.open(.performance) }
        }
    }
}

private struct TrackRow: View {
    var track: TrainingTrack
    var state: TrainingState?

    var body: some View {
        let quiz = state?.quizzes[track.quiz], done = state?.lessonsDone(track) ?? 0
        Card {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(track.number.isEmpty ? "" : "\(track.number). ")\(track.title)").textRole(.titleM).foregroundStyle(Theme.text)
                    if !track.subtitle.isEmpty { Text(track.subtitle).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    Text("\(state == nil ? "\(track.lessons.count)" : "\(done) of \(track.lessons.count)") lessons \u{00B7} \(track.minutes) minutes\(track.badge.isEmpty ? "" : " \u{00B7} \(track.badge)")").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    if let quiz { Text(quiz.passed ? "\u{2713} Quiz passed, \(quiz.best)%" : "Quiz not passed yet, best \(quiz.best)%").textRole(.labelL).foregroundStyle(Theme.text) }
                }
                Spacer()
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
            }
        }
        .contentShape(Rectangle())
    }
}

/// "Should you be trading now?": asked before the course opens.
private struct GateCard: View {
    @EnvironmentObject private var hub: HubModel
    @ObservedObject var desk: TrainingDesk
    var state: TrainingState
    var support: [SupportPlace]
    @State private var gate = TrainingGate()
    @Environment(\.openURL) private var openURL

    var body: some View {
        Card("Should you be trading now?", note: state.gate == .hold
             ? "From your answers, trading could do you real harm at the moment, so the course is paused. You can answer again when things are better, or talk to \(hub.brandName)."
             : "Answer honestly before the quizzes and drills count. It takes a minute.") {
            if state.gate == .hold {
                ForEach(state.reasons, id: \.self) { Text("\u{2022} \($0)").textRole(.bodyM) }
                Text("Free and confidential help in the UK").textRole(.titleS)
                ForEach(support) { place in
                    VStack(alignment: .leading, spacing: 2) {
                        Text([place.name, place.phone].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")).textRole(.titleS)
                        if !place.note.isEmpty { Text(place.note).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                        if let url = place.url { Button("Open their website") { openURL(url) }.frame(minHeight: Theme.minTap) }
                    }
                }
            }
            ForEach(TrainingGate.questions, id: \.key) { q in
                if q.key == "using_borrowed_money" { Text("Turn these on only if they are true").textRole(.titleS).padding(.top, Theme.Space.xs) }
                SwitchRow(q.label, isOn: Binding(get: { gate.ticked.contains(q.key) }, set: { on in if on { gate.ticked.insert(q.key) } else { gate.ticked.remove(q.key) } }))
            }
            WideButton(desk.busy ? "One moment\u{2026}" : state.gate == .hold ? "Send my answers again" : "Send my answers", .main) { Task { await desk.pass(hub, gate) } }.disabled(desk.busy)
        }
    }
}

/// Reads a lesson aloud with the voice of the device.
@MainActor
private final class Reader: NSObject, ObservableObject, AVSpeechSynthesizerDelegate {
    @Published private(set) var speaking = false
    private let voice = AVSpeechSynthesizer()

    override init() { super.init(); voice.delegate = self }

    func toggle(_ text: String, speed: Double) {
        if speaking { stop(); return }
        let words = AVSpeechUtterance(string: text)
        words.rate = min(AVSpeechUtteranceMaximumSpeechRate, AVSpeechUtteranceDefaultSpeechRate * Float(1 + (speed - 1) * 0.4))
        words.voice = AVSpeechSynthesisVoice(language: "en-GB")
        speaking = true
        voice.speak(words)
    }
    func stop() { voice.stopSpeaking(at: .immediate); speaking = false }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        Task { @MainActor in self.speaking = self.voice.isSpeaking }
    }
}

private struct TrackPage: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @ObservedObject var desk: TrainingDesk
    var track: TrainingTrack
    var launch: (String) -> Void
    @StateObject private var reader = Reader()
    @State private var at = 0
    @State private var speed = 1.0
    @State private var answers: [Int: Int] = [:]
    @State private var result: QuizResult?
    @Environment(\.openURL) private var openURL

    private var lesson: TrainingLesson? { track.lessons.indices.contains(at) ? track.lessons[at] : nil }
    private func done(_ l: TrainingLesson) -> Bool { desk.state?.done.contains(l.id) == true }
    /// Why nothing can be marked or sent, if so.
    private var closed: String? { desk.state == nil ? "Sign in to keep your progress." : desk.cleared ? nil : "Answer \u{201C}Should you be trading now?\u{201D} first." }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                if let problem = desk.problem { ProblemLine(problem) }
                if track.lessons.count > 1 {
                    Card("Lessons") {
                        ChoiceList(options: track.lessons.enumerated().map { i, l in (value: i, label: "\(i + 1). \(l.title)\(done(l) ? ", done" : ", \(l.minutes) min")") }, selection: $at)
                    }
                }
                if let lesson { reading(lesson) }
                if !track.drill.isEmpty { WideButton("Practise it: open the drill") { launch(track.drill) } }
                if !track.questions.isEmpty { quiz }
                if let closed {
                    Text(closed).textRole(.bodyM)
                    if desk.state == nil { WideButton("Sign in") { router.open(.profile) } }
                }
            }
            .padding(Theme.Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.background)
        .navigationTitle(track.title)
        .onChange(of: at) { _, _ in reader.stop() }
        .onDisappear { reader.stop() }
    }

    private func reading(_ l: TrainingLesson) -> some View {
        Card(l.title, note: l.summary.isEmpty ? nil : l.summary) {
            HStack(spacing: Theme.Space.s) {
                WideButton(reader.speaking ? "Stop reading" : "Read it to me") { reader.toggle(l.spoken, speed: speed) }
                Picker("Speed", selection: $speed) { ForEach([1.0, 1.25, 1.5], id: \.self) { Text("\(Format.volume($0))x").tag($0) } }.pickerStyle(.menu).fixedSize()
            }
            Text(l.body).textRole(.bodyL).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            if !l.takeaways.isEmpty {
                Text("Remember").textRole(.titleS)
                ForEach(Array(l.takeaways.enumerated()), id: \.offset) { _, t in Text("\u{2022} \(t)").textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
            }
            if let url = WebLink.url(l.video) { WideButton("Watch the video") { openURL(url) } }
            HStack(spacing: Theme.Space.s) {
                WideButton(done(l) ? "\u{2713} Done" : "Mark as done", .main) { Task { await desk.send(hub) { try await $0.completeLesson(l.id) } } }
                    .disabled(done(l) || desk.busy || closed != nil)
                if at + 1 < track.lessons.count { WideButton("Next lesson") { at += 1 } }
            }
        }
    }

    private var quiz: some View {
        Card("Quiz", note: "\(track.passPercent)% or more passes.") {
            ForEach(Array(track.questions.enumerated()), id: \.element.id) { i, q in
                VStack(alignment: .leading, spacing: Theme.Space.xs) {
                    Text("\(i + 1). \(q.prompt)").textRole(.titleS).fixedSize(horizontal: false, vertical: true)
                    ChoiceList(options: q.options.enumerated().map { (value: $0.offset, label: $0.element) }, selection: Binding(get: { answers[i] ?? -1 }, set: { answers[i] = $0; result = nil }))
                    if let answer = result?.answers[q.id] { Text("\(answer.correct ? "\u{2713} Right." : "\u{2715} Not right.") \(answer.why)").textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
                }
            }
            if let result { Text(result.passed ? "\u{2713} Passed with \(result.score)%." : "\(result.score)%. You need \(result.pass)%: read the notes above and try again.").textRole(.titleM) }
            let left = track.questions.indices.filter { answers[$0] == nil }.count
            WideButton(desk.busy ? "One moment\u{2026}" : left > 0 ? "\(left) still to answer" : "Send my answers", .main) {
                Task {
                    let list = track.questions.indices.map { answers[$0] ?? 0 }
                    var reply: QuizResult?
                    await desk.send(hub) { reply = try await $0.answerQuiz(track.quiz, list); return reply?.state ?? TrainingState.empty }
                    result = reply
                }
            }
            .disabled(left > 0 || desk.busy || closed != nil)
        }
    }
}

// MARK: - drills

private struct DrillsView: View {
    @EnvironmentObject private var hub: HubModel
    @ObservedObject var desk: TrainingDesk
    @Binding var chosen: String
    @State private var run = DrillRun(TrainingDrill.all[0])
    @State private var marked: Double?
    @State private var typed = ""
    @State private var stop = ""
    @State private var target = ""
    @State private var risk = 0.5
    @State private var grade: DrillGrade?
    @State private var note: String?

    private var drill: TrainingDrill { TrainingDrill.all.first { $0.id == chosen } ?? TrainingDrill.all[0] }

    var body: some View {
        ChoiceBar(options: TrainingDrill.all.map { (value: $0.id, label: $0.mode == .replay ? "Play the trade" : "Mark the chart") }, selection: $chosen)
        Card(drill.title, note: drill.prompt) {
            BarsChart(bars: run.bars, digits: 2, levels: levels, words: "\(run.bars.count) recorded gold candles", press: markable ? { marked = ($0 * 100).rounded() / 100; typed = Format.price(marked ?? 0, digits: 2); grade = nil } : nil)
                .frame(height: 300)
            if case let .mark(price, within) = drill.mode { mark(price, within) } else { replay }
            if let grade {
                Text("\(grade.passed ? "\u{2713} Passed" : "Not passed yet"), \(Format.volume(grade.score)) out of 100").textRole(.titleM)
                Text(grade.words).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
            }
            if let note { Text(note).textRole(.bodyM) }
            if !desk.cleared { Text(desk.state == nil ? "Sign in to have your result kept." : "Your result is kept once you have answered \u{201C}Should you be trading now?\u{201D} on Course.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
        .onAppear { if run.drill.id != chosen { again() } }
        .onChange(of: chosen) { _, _ in again() }
    }

    private var markable: Bool { drill.mode != .replay }

    private var levels: [BarsChart.Level] {
        if case let .mark(price, _) = drill.mode {
            // A price far off the candles would only squash them.
            let near = marked.flatMap { mark in run.bars.contains { abs($0.close - mark) < 150 } ? mark : nil }
            return (near.map { [BarsChart.Level(price: $0, label: "Your mark", color: Theme.accent)] } ?? []) + (grade != nil ? [BarsChart.Level(price: price, label: "Last higher low", color: Theme.text, dashed: true)] : [])
        }
        guard let t = run.open else { return [] }
        return [BarsChart.Level(price: t.entry, label: t.buy ? "\u{25B2} Buy" : "\u{25BC} Sell", color: Theme.accent), BarsChart.Level(price: t.stop, label: "Stop", color: Theme.down, dashed: true), BarsChart.Level(price: t.target, label: "Target", color: Theme.up, dashed: true)]
    }

    private func again() { run = DrillRun(drill); marked = nil; typed = ""; grade = nil; note = nil }

    @ViewBuilder private func mark(_ price: Double, _ within: Double) -> some View {
        HStack(spacing: Theme.Space.s) {
            TextField("Or type the price", text: $typed).keys(.decimal).fieldBox().onChange(of: typed) { _, now in
                let value = TypedNumber.read(now).flatMap { $0 > 0 ? $0 : nil }
                if value != marked { marked = value; grade = nil }
            }
            WideButton("Mark it", .main) { finish(DrillGrade.mark(TypedNumber.read(typed) ?? 0, target: price, within: within)) }.disabled(desk.busy)
        }
    }

    @ViewBuilder private var replay: some View {
        let away = TypedNumber.read(stop) ?? 0, far = TypedNumber.read(target) ?? 0
        Text("\(run.bars.count) of \(drill.bars.count) candles").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        HStack(spacing: Theme.Space.s) {
            WideButton("+1 candle") { run.step(1) }
            WideButton("+4 candles") { run.step(4) }
        }
        .disabled(run.isAtEnd)
        if let open = run.open {
            HStack(spacing: Theme.Space.s) {
                WideButton(open.atEntry ? "Stop is at entry" : "Stop to entry") { run.toBreakeven() }.disabled(open.atEntry)
                WideButton("Close it") { run.close() }
            }
        } else if !run.isAtEnd {
            Text("Risk on this trade").textRole(.bodyM)
            Chips(options: [0.25, 0.5, 1, 2.5].map { (value: $0, label: "\(Format.volume($0))%") }, picked: { $0 == risk }) { risk = $0 }
            HStack(spacing: Theme.Space.s) {
                TextField("Stop, in dollars away", text: $stop).keys(.decimal).fieldBox()
                TextField("Target, in dollars away", text: $target).keys(.decimal).fieldBox()
            }
            if away <= 0 || far <= 0 { Text("This drill is about planning both: type how far the stop and the target are.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            HStack(spacing: Theme.Space.s) {
                WideButton("\u{25BC} Practice sell") { order(false, away, far) }
                WideButton("\u{25B2} Practice buy") { order(true, away, far) }
            }
            .disabled(away <= 0 || far <= 0)
        }
        ForEach(run.trades) { t in
            Text("\(t.buy ? "\u{25B2} Bought" : "\u{25BC} Sold") at \(Format.price(t.entry, digits: 2)), risk \(Format.volume(t.risk))%: \(t.result.map { "\(Format.signed($0, digits: 2)) times the risk, \(t.why)" } ?? "open"). Best \(Format.signed(t.best, digits: 2)), worst \(Format.signed(-t.worst, digits: 2)).")
                .textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
        }
        HStack(spacing: Theme.Space.s) {
            WideButton("Mark my session", .main) { finish(run.grade()) }.disabled(run.trades.isEmpty || desk.busy)
            WideButton("Start again") { again() }
        }
    }

    private func order(_ buy: Bool, _ away: Double, _ far: Double) { run.order(buy: buy, stopAway: away, targetAway: far, risk: risk); grade = nil }

    private func finish(_ result: DrillGrade) {
        grade = result
        note = nil
        guard desk.cleared else { return }
        let id = drill.id
        Task { if await desk.send(hub, { try await $0.submitDrill(id, result) }) { note = result.passed ? "Kept on your record." : "Kept as an attempt. Try again when you are ready." } }
    }
}

// MARK: - Pine

private struct PineLab: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var chart: ChartDesk
    @EnvironmentObject private var router: Router
    @ObservedObject var desk: TrainingDesk
    @State private var chosen = PineExercise.all[0].id
    @State private var source = PineExercise.all[0].source
    @State private var drawn: DrawnStudy?
    @State private var problem: String?
    @State private var note: String?
    @State private var running = false

    private var exercise: PineExercise { PineExercise.all.first { $0.id == chosen } ?? PineExercise.all[0] }
    private var over: [(values: [Double], color: Color)] {
        guard let drawn, drawn.overlay else { return [] }
        return drawn.lines.enumerated().map { i, line in (values: line.values, color: colors[i % colors.count]) }
    }
    private var colors: [Color] { [Theme.accent, Theme.caution, Theme.up, Theme.down] }

    var body: some View {
        ChoiceBar(options: PineExercise.all.map { (value: $0.id, label: $0.title) }, selection: $chosen)
        Card(exercise.title, note: exercise.goal) {
            TextEditor(text: $source).font(.system(.footnote, design: .monospaced)).frame(minHeight: 170).autocorrectionDisabled().asTyped()
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
                .accessibilityLabel("The script")
            HStack(spacing: Theme.Space.s) {
                WideButton(running ? "Running\u{2026}" : "Run it on the gold candles", .main) { Task { await run() } }.disabled(running)
                WideButton("Open in Pine Studio") { chart.toEdit = ChartScript(title: exercise.title, source: source); router.open(.pine) }
            }
            if let problem { ProblemLine(problem) }
            BarsChart(bars: DrillsBars.gold, digits: 2, lines: over, words: "45 recorded gold candles")
                .frame(height: 260)
            if let drawn {
                ForEach(Array(drawn.lines.enumerated()), id: \.offset) { i, line in
                    if drawn.overlay { Label("\(line.name) \(line.values.last(where: \.isFinite).map { Format.number($0) } ?? "")", systemImage: "minus").textRole(.bodyM).foregroundStyle(colors[i % colors.count]) }
                    else {
                        Text("\(line.name), now \(line.values.last(where: \.isFinite).map { Format.number($0) } ?? "\u{2014}")").textRole(.titleS)
                        CurveLine(values: line.values.filter(\.isFinite), label: line.name, color: colors[i % colors.count])
                    }
                }
                ForEach(Array(drawn.levels.enumerated()), id: \.offset) { _, level in Text("\(level.name): \(Format.volume(level.price))").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            if let note { Text(note).textRole(.bodyM) }
        }
        .onChange(of: chosen) { _, _ in source = exercise.source; drawn = nil; problem = nil; note = nil }
    }

    private func run() async {
        running = true
        defer { running = false }
        problem = nil; note = nil
        do {
            let bars = DrillsBars.gold
            let result = ScriptDrawing.read(try await LocalPineEngine.chart(source: source, symbol: "XAUUSD", tf: "H1", bars: bars, inputs: [:]), id: "lab", title: exercise.title, bars: bars)
            if let wrong = result.problem { problem = wrong; drawn = nil; return }
            drawn = result
        } catch { problem = error.localizedDescription; drawn = nil; return }
        guard desk.cleared else { note = "It ran."; return }
        let grade = DrillGrade(passed: true, score: 100, words: "Ran \(exercise.title) on the training candles.")
        if await desk.send(hub, { try await $0.submitDrill(PineExercise.drill, grade) }) { note = "It ran, and the Pine exercise is kept on your record." }
    }
}

private enum DrillsBars { static let gold = TrainingDrill.all[0].bars }

// MARK: - calculators

private struct TrainingTools: View {
    @EnvironmentObject private var model: AppModel
    @State private var market = SizeMarket.all[0].id
    @State private var balance = 10_000.0
    @State private var risk = 1.0
    @State private var entry = 0.0
    @State private var stop = 0.0
    @State private var winRate = 45.0
    @State private var reward = 2.0
    @State private var riskEach = 0.75
    @State private var trades = 100.0
    @State private var limit = 10.0

    var body: some View {
        size
        ruin
        TimelineView(.periodic(from: .now, by: 30)) { time in sessions(TradingSession.all(at: time.date)) }
    }

    private var size: some View {
        let m = SizeMarket.all.first { $0.id == market } ?? SizeMarket.all[0]
        let work = PositionSize.work(balance: balance, risk: risk, entry: entry, stop: stop, contract: m.contract)
        return Card("How big a trade", note: "The size that loses no more than you choose if the stop is hit. For an account in US dollars.") {
            HStack {
                Text("Market").textRole(.bodyM)
                Spacer()
                Picker("Market", selection: $market) { ForEach(SizeMarket.all) { Text($0.label).tag($0.id) } }.pickerStyle(.menu).labelsHidden()
            }
            NumberRow(label: "Balance", value: balance) { balance = $0 }
            if let now = model.state?.balance, now > 0, now != balance { WideButton("Use this account\u{2019}s balance") { balance = now } }
            NumberRow(label: "Risk on the trade, %", value: risk) { risk = $0 }
            NumberRow(label: "Entry price", value: entry) { entry = $0 }
            NumberRow(label: "Stop price", value: stop) { stop = $0 }
            HStack {
                Metric(label: "Size", value: "\(Format.volume(work.lots)) lots")
                Metric(label: "Loses at the stop", value: "\(Format.number(work.loses)) (\(Format.number(work.losesPercent))%)")
                Metric(label: "Stop is away", value: Format.price(work.distance, digits: m.digits))
            }
            if let warning = work.warning { ProblemLine(warning) }
            Text("Your broker\u{2019}s own lot size can differ. The chart\u{2019}s order shows the money for your account.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        .onChange(of: market) { _, _ in entry = 0; stop = 0 }
    }

    private var ruin: some View {
        let average = Expectancy.work(winRate: winRate, reward: reward, risk: riskEach, trades: trades)
        let result = RiskOfRuin.work(winRate: winRate, reward: reward, risk: riskEach, trades: trades, limit: limit)
        return Card("How bad can it get", note: "400 made-up runs of the same trader. It shows how the risk on each trade changes the chance of hitting a loss limit.") {
            NumberRow(label: "Trades won, %", value: winRate) { winRate = $0 }
            NumberRow(label: "Win for each 1 risked", value: reward) { reward = $0 }
            NumberRow(label: "Risk on each trade, %", value: riskEach) { riskEach = $0 }
            NumberRow(label: "Trades", value: trades) { trades = $0 }
            NumberRow(label: "Loss limit, %", value: limit) { limit = $0 }
            HStack {
                Metric(label: "Chance of hitting \(Format.volume(limit))%", value: "\(Format.volume(result.ruin))%")
                Metric(label: "Average trade", value: "\(Format.signed(average.each, digits: 2)) of its risk")
            }
            HStack {
                Metric(label: "Deepest drop, 95 of 100 runs", value: "\(Format.volume(result.usualWorstDrop))%")
                Metric(label: "Losses in a row, 95 of 100 runs", value: "\(result.losingRun)")
            }
            Text("You break even at \(Format.number(average.breakevenWinRate, digits: 1))% won. \(average.words)").textRole(.bodyM)
        }
    }

    private func sessions(_ now: (clock: String, overlap: Bool, sessions: [TradingSession])) -> some View {
        Card("Which markets are open", note: "\(now.clock). \(now.overlap ? "London and New York are both open: gold is at its busiest." : "London and New York are not both open: watch the spread.")") {
            ForEach(now.sessions) { s in
                VStack(alignment: .leading, spacing: 2) {
                    HStack { Text(s.name).textRole(.titleS); Spacer(); Text(s.open ? "\u{25CF} Open" : "\u{25CB} Closed").textRole(.labelL) }
                    Text("\(s.hours). \(s.note)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            }
        }
    }
}
