import DeskKit
import SwiftUI

/// The trader's own rules for the account in use. None are set for them. A
/// rule changes at once in its first 24 hours; after that a change waits.
struct RulesView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var book: Rulebook?
    @State private var problem: String?
    @State private var note: String?
    @State private var busy = false
    @State private var sheet: Open?
    @State private var removing: RuleLine?

    /// What is open over the page.
    enum Open: Identifiable {
        case add
        case form(RuleDraft, id: String?)
        case pack(RulePack)
        case read(RuleReading)
        var id: String {
            switch self {
            case .add: return "add"
            case let .form(d, id): return "form \(id ?? "new") \(d.kind)"
            case let .pack(p): return "pack \(p.name)"
            case .read: return "read"
            }
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) {
                Text(RuleWords.about).textRole(.bodyM).foregroundStyle(Theme.textMuted)
                if model.hasAccount { rules } else {
                    Card("Add an account first", note: "Your rules belong to the account they protect.") {
                        WideButton("Accounts", .main) { router.open(.accounts) }
                    }
                }
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .refreshable { await load() }
        .task(id: "\(model.account?.text ?? "")|\(model.client != nil)") {
            book = nil
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: 60_000_000_000)
            }
        }
        .sheet(item: $sheet) { open in
            RuleSheet(open: open, canRead: model.client != nil,
                      add: { rules in add(rules) }, change: { id, rule in change(id, rule) },
                      read: { text in try await reading(text) })
                .sheetRoom(height: 640)
        }
        .confirmationDialog("Remove this rule?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { line in
            Button("Remove", role: .destructive) { remove(line) }
            Button("Keep it", role: .cancel) {}
        } message: { line in
            Text(book?.isFree(line) == true ? "\(line.text)\nIt comes off now." : "\(line.text)\nIt comes off in 24 hours. Until then it stands.")
        }
    }

    // MARK: - parts

    @ViewBuilder private var rules: some View {
        if let problem { ProblemLine(problem) }
        if let note { Text(note).textRole(.bodyM) }
        WideButton("Add a rule", .main) { sheet = .add }.disabled(book == nil || busy)
        if let book {
            if book.rules.isEmpty {
                EmptyCard(title: RuleWords.none, message: "Add one when you want one. Trading works without any.")
            }
            ForEach(book.rules) { line in card(line, book) }
        } else if problem == nil {
            ProgressView().frame(maxWidth: .infinity)
        }
        if model.onPaper, model.hasMt5 || !(model.rulebook?.rules.isEmpty ?? true) {
            Text("Your MT5 account\u{2019}s own rules are checked on this paper account too.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
    }

    private func card(_ line: RuleLine, _ book: Rulebook) -> some View {
        let waiting = book.waiting(line.id)
        return Card {
            Text(line.text).textRole(.titleM)
            if line.links.count > 1 {
                ForEach(Array(line.links.enumerated()), id: \.offset) { i, link in
                    Text("\(i < line.fired ? "\u{2713}" : "\(i + 1).") \(link)").textRole(.bodyM)
                        .foregroundStyle(i < line.fired ? Theme.text : Theme.textMuted)
                }
                Text(line.fired == 0 ? "No step reached today" : "\(line.fired) of \(line.links.count) steps reached")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            if let waiting {
                Text(RuleWords.pending(waiting, nowMs: book.nowMs) + (waiting.text.map { ". It becomes: \($0)" } ?? "")).textRole(.titleS)
                WideButton("Keep it as it is") { keep(line) }.disabled(busy)
            } else {
                Text(RuleWords.change(line, nowMs: book.nowMs)).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            HStack(spacing: Theme.Space.s) {
                WideButton("Change\u{2026}") { edit(line) }.disabled(busy)
                WideButton("Remove\u{2026}", .danger) { removing = line }.disabled(busy || waiting?.removes == true)
            }
        }
    }

    // MARK: - actions

    private func load() async {
        do {
            if model.onPaper {
                book = try await model.paperRulebook(fresh: true).view(nowMs: AppModel.nowMs())
            } else {
                guard let client = model.client else {
                    if book == nil { problem = "Your MT5 account is not connected, so its rules cannot be read." }
                    return
                }
                let fresh = try await client.rulebook()
                book = fresh
                model.rulebook = fresh
            }
            problem = nil
        } catch { if !(error is CancellationError) { problem = words(error) } }
    }

    private func words(_ error: Error) -> String {
        if let e = error as? DeskError { return RuleWords.problem(e) }
        return model.describe(error)
    }

    private func reading(_ text: String) async throws -> RuleReading {
        guard let client = model.client else { throw TradeProblem("Reading rules from words needs an MT5 account connected. Choose a kind of rule instead.") }
        do { return try await client.readRules(text) } catch { throw TradeProblem(words(error)) }
    }

    private func perform(_ done: @escaping (Rulebook) -> String, _ work: @escaping () async throws -> Rulebook) {
        busy = true; problem = nil; note = nil
        Task {
            do {
                let fresh = try await work()
                book = fresh
                if !model.onPaper { model.rulebook = fresh }
                note = done(fresh)
            } catch { problem = words(error); await reloadQuietly() }
            busy = false
        }
    }
    /// After a failure part of it may be in: show what there is, and keep the words about the failure.
    private func reloadQuietly() async {
        let said = problem
        await load()
        problem = said
    }

    private func add(_ rules: [[String: Any]]) {
        sheet = nil
        let have = book?.rules.map(\.rule) ?? []
        let new = rules.filter { rule in !have.contains { RuleDraft.same($0, rule) } }
        guard !new.isEmpty else { note = "You already have \(rules.count == 1 ? "that rule" : "those rules")."; return }
        let words = "\(new.count) rule\(new.count == 1 ? "" : "s") added. Every order is checked against \(new.count == 1 ? "it" : "them") from now on."
        let client = model.client, paper = model.onPaper
        perform({ _ in words }) {
            var last = Rulebook()
            for rule in new {
                if paper { last = try await model.changePaperRule(.add(rule)) }
                else if let client { last = try await client.addRule(rule) }
            }
            return last
        }
    }

    private func edit(_ line: RuleLine) {
        guard let draft = RuleDraft.from(rule: line.rule) else {
            note = "This rule has parts this form cannot show. Change it on the web, or remove it and add a new one."
            return
        }
        sheet = .form(draft, id: line.id)
    }

    private func change(_ id: String, _ rule: [String: Any]) {
        sheet = nil
        let client = model.client, paper = model.onPaper
        perform({ $0.waiting(id) == nil ? "Rule changed." : "The change comes in after 24 hours. The old rule stands until then." }) {
            if paper { return try await model.changePaperRule(.change(id: id, rule)) }
            guard let client else { throw TradeProblem("The account is not connected.") }
            return try await client.changeRule(id, rule)
        }
    }

    private func remove(_ line: RuleLine) {
        let id = line.id, client = model.client, paper = model.onPaper
        perform({ $0.waiting(id) == nil ? "Rule removed." : "The rule comes off in 24 hours." }) {
            if paper { return try await model.changePaperRule(.remove(id: id)) }
            guard let client else { throw TradeProblem("The account is not connected.") }
            return try await client.removeRule(id)
        }
    }

    private func keep(_ line: RuleLine) {
        let id = line.id, client = model.client, paper = model.onPaper
        perform({ _ in "The rule stays as it is." }) {
            if paper { return try await model.changePaperRule(.keep(id: id)) }
            guard let client else { throw TradeProblem("The account is not connected.") }
            return try await client.keepRule(id)
        }
    }
}

/// Adding or changing a rule: in the trader's own words, from a ready-made
/// set, or one kind at a time.
struct RuleSheet: View {
    @Environment(\.dismiss) private var dismiss
    var open: RulesView.Open
    var canRead: Bool
    var add: ([[String: Any]]) -> Void
    var change: (String, [String: Any]) -> Void
    var read: (String) async throws -> RuleReading

    var body: some View {
        NavigationStack {
            Group {
                switch open {
                case .add: RuleAddView(canRead: canRead, add: add, read: read)
                case let .form(draft, id):
                    RuleForm(draft: draft, isNew: id == nil) { rule in if let id { change(id, rule) } else { add([rule]) } }
                case let .pack(pack): RulePackView(pack: pack, add: add)
                case let .read(reading): RuleReadingView(reading: reading, add: add)
                }
            }
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}

struct RuleAddView: View {
    var canRead: Bool
    var add: ([[String: Any]]) -> Void
    var read: (String) async throws -> RuleReading
    @State private var text = ""
    @State private var reading: RuleReading?
    @State private var showReading = false
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        List {
            if canRead {
                Section {
                    TextField("Such as: never risk more than 1 percent", text: $text, axis: .vertical).lineLimit(3...8)
                    Button(busy ? "Reading\u{2026}" : "Read my rules") {
                        busy = true
                        Task {
                            do { reading = try await read(text); problem = nil; showReading = true } catch { problem = error.localizedDescription }
                            busy = false
                        }
                    }
                    .frame(minHeight: Theme.minTap)
                    .disabled(busy || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || text.count > RuleReading.longest)
                    if let problem { ProblemLine(problem) }
                } header: { Text("In your own words") } footer: { Text("You see what was understood before anything is saved.") }
            }
            Section("Ready-made sets") {
                ForEach(RulePack.all) { pack in
                    NavigationLink { RulePackView(pack: pack, add: add) } label: { SettingsLinkLabel(title: pack.name, summary: pack.about) }
                }
            }
            RuleKindSections(add: add)
        }
        .navigationTitle("Add a rule")
        .smallTitle()
        .navigationDestination(isPresented: $showReading) {
            if let reading { RuleReadingView(reading: reading, add: add) }
        }
    }
}

struct RulePackView: View {
    var pack: RulePack
    var add: ([[String: Any]]) -> Void

    var body: some View {
        List {
            Section { Text(pack.about).textRole(.bodyL) }
            Section("What it adds") {
                ForEach(Array(pack.rules.enumerated()), id: \.offset) { _, draft in RulePreview(words: draft.words) }
            }
            Section {
                WideButton("Add \(pack.rules.count == 1 ? "this rule" : "these \(pack.rules.count) rules")", .main) { add(pack.rules.map(\.rule)) }
            } footer: { Text("Free to change for 24 hours. After that a change waits 24 hours.") }
        }
        .navigationTitle(pack.name)
        .smallTitle()
    }
}

/// What a rule does, step by step.
struct RulePreview: View {
    var words: [String]
    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            ForEach(Array(words.enumerated()), id: \.offset) { i, line in
                Text(words.count > 1 ? "\(i + 1). \(line)" : line).textRole(.bodyM)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// What was understood from the trader's own words, to tick before saving.
struct RuleReadingView: View {
    var reading: RuleReading
    var add: ([[String: Any]]) -> Void
    @State private var off: Set<Int> = []

    var body: some View {
        let picked = reading.rules.filter { !off.contains($0.id) }
        List {
            if reading.rules.isEmpty { Text("None of that could be read as a rule. Try shorter sentences, or choose a kind of rule.").textRole(.bodyM) }
            ForEach(reading.rules) { r in
                Toggle(isOn: Binding(get: { !off.contains(r.id) }, set: { if $0 { _ = off.remove(r.id) } else { _ = off.insert(r.id) } })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(r.text).textRole(.bodyL)
                        Text("From \u{201C}\(r.sentence)\u{201D}").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                }
            }
            if !reading.unread.isEmpty {
                Section {
                    ForEach(Array(reading.unread.enumerated()), id: \.offset) { _, s in
                        NavigationLink { RuleQuestionView(sentence: s, add: add) } label: { SettingsLinkLabel(title: "\u{201C}\(s)\u{201D}", summary: "Help me set this one up") }
                    }
                } header: { Text("Not understood") }
            }
            if !reading.rules.isEmpty {
                WideButton("Add \(picked.count) rule\(picked.count == 1 ? "" : "s")", .main) { add(picked.map(\.rule)) }.disabled(picked.isEmpty)
            }
        }
        .navigationTitle("Is this right?")
        .smallTitle()
    }
}

struct RuleForm: View {
    @State var draft: RuleDraft
    var isNew: Bool
    var save: ([String: Any]) -> Void

    init(draft: RuleDraft, isNew: Bool, save: @escaping ([String: Any]) -> Void) {
        _draft = State(initialValue: draft); self.isNew = isNew; self.save = save
    }

    var body: some View {
        Form {
            what
            when
            Section("When it is broken") { doesPicker($draft.does, RuleDraft.doesFor(draft.kind), minutes: $draft.minutes) }
            if draft.info.chain { steps }
            Section {
                RulePreview(words: draft.words)
                if let problem = draft.problem { ProblemLine(problem) }
                WideButton(isNew ? "Add this rule" : "Save", .main) { save(draft.rule) }.disabled(draft.problem != nil)
            } header: { Text("What it does") } footer: {
                Text(isNew ? "Free to change for 24 hours. After that a change waits 24 hours." : "Within its first 24 hours a rule changes at once. After that the change waits 24 hours, and the old rule stands until then.")
            }
        }
        .navigationTitle(isNew ? "New rule" : "Change rule")
        .smallTitle()
    }

    private var what: some View {
        Section {
            Picker("Rule", selection: Binding(get: { draft.kind }, set: { draft = draft.withKind($0) })) {
                ForEach(RuleKind.all) { Text($0.label).tag($0.key) }
            }
            .longPicker()
            if let unit = draft.info.unit {
                LabeledContent(unit.prefix(1).uppercased() + String(unit.dropFirst())) {
                    TextField("Number", text: $draft.value).keys(.decimal).multilineTextAlignment(.trailing)
                }
                .frame(minHeight: Theme.minTap)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        ForEach(draft.info.quick, id: \.self) { n in
                            FilterChip(title: Format.volume(n), selected: draft.value == Format.volume(n)) { draft.value = Format.volume(n) }
                        }
                    }
                }
            }
        }
    }

    private var when: some View {
        Section {
            LabeledContent("Markets") {
                TextField("All, or XAUUSD, EURUSD", text: $draft.markets)
                    .allCapitals().autocorrectionDisabled().multilineTextAlignment(.trailing)
            }
            .frame(minHeight: Theme.minTap)
            Picker("Trades", selection: $draft.who) {
                Text("All trades").tag("all")
                Text("Your own only").tag("own")
                Text("Automatic only").tag("auto")
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Theme.Space.s) {
                    ForEach(1...7, id: \.self) { day in
                        FilterChip(title: RuleDraft.dayNames[day - 1], selected: draft.days.contains(day)) {
                            if let i = draft.days.firstIndex(of: day) { draft.days.remove(at: i) } else { draft.days.append(day) }
                        }
                    }
                }
            }
            LabeledContent("From") { TextField("08:00", text: $draft.from).keys(.times).multilineTextAlignment(.trailing) }
                .frame(minHeight: Theme.minTap)
            LabeledContent("To") { TextField("17:00", text: $draft.to).keys(.times).multilineTextAlignment(.trailing) }
                .frame(minHeight: Theme.minTap)
            Picker("Clock", selection: $draft.zone) {
                ForEach(RuleDraft.zones, id: \.value) { Text($0.label).tag($0.value) }
            }
        } header: { Text("Where and when") } footer: { Text("Leave days and times empty for always.") }
    }

    private var steps: some View {
        Section {
            ForEach(draft.steps.indices, id: \.self) { i in step(i) }
            if draft.canAddStep {
                Button("Add a step") { draft.steps.append(draft.nextStep) }.frame(minHeight: Theme.minTap)
            }
        } header: { Text("And then") } footer: { Text("A step comes in only after the one above it.") }
    }

    @ViewBuilder private func step(_ i: Int) -> some View {
        // A row can be drawn once more while it is being removed.
        if draft.steps.indices.contains(i) {
            let before = draft.above(i), s = draft.steps[i]
            VStack(alignment: .leading, spacing: Theme.Space.s) {
                Text("Step \(i + 2)").textRole(.titleS)
                Picker("If this happens next", selection: Binding(get: { s.on }, set: { on in setTrigger(i, on, before) })) {
                    ForEach(RuleDraft.triggersAfter(before), id: \.self) { Text($0.label).tag($0) }
                }
                if s.on != .atOnce {
                    LabeledContent(s.on == .losses ? "How many more" : "Percent") {
                        TextField("Number", text: field(i, \.value)).keys(.decimal).multilineTextAlignment(.trailing)
                    }
                    .frame(minHeight: Theme.minTap)
                }
                doesPicker(Binding(get: { s.does }, set: { does in if draft.steps.indices.contains(i) { draft.steps[i].does = does } }),
                           RuleDraft.doesAfter(before, s.on), minutes: field(i, \.minutes))
                Button("Remove this step", role: .destructive) { draft.steps.remove(at: i) }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
            }
        }
    }

    private func field(_ i: Int, _ path: WritableKeyPath<RuleStep, String>) -> Binding<String> {
        Binding(get: { draft.steps.indices.contains(i) ? draft.steps[i][keyPath: path] : "" },
                set: { if draft.steps.indices.contains(i) { draft.steps[i][keyPath: path] = $0 } })
    }

    private func setTrigger(_ i: Int, _ on: RuleTrigger, _ before: RuleDoes) {
        guard draft.steps.indices.contains(i) else { return }
        let can = RuleDraft.doesAfter(before, on)
        draft.steps[i].on = on
        if on == .atOnce { draft.steps[i].value = "" } else if draft.steps[i].value.isEmpty { draft.steps[i].value = "1" }
        if !can.contains(draft.steps[i].does), let first = can.first { draft.steps[i].does = first }
    }

    @ViewBuilder private func doesPicker(_ does: Binding<RuleDoes>, _ options: [RuleDoes], minutes: Binding<String>) -> some View {
        Picker("Do this", selection: does) {
            ForEach(options, id: \.self) { Text($0.label).tag($0) }
        }
        if does.wrappedValue == .pauseMinutes {
            LabeledContent("For how many minutes") {
                TextField("30", text: minutes).keys(.whole).multilineTextAlignment(.trailing)
            }
            .frame(minHeight: Theme.minTap)
        }
    }
}
