import DeskKit
import SwiftUI

/// "Help me set this one up": the engine asks about a sentence it could not
/// read, one short question at a time. Only "Add this rule" saves anything.
struct RuleQuestionView: View {
    @EnvironmentObject private var model: AppModel
    var sentence: String
    var add: ([[String: Any]]) -> Void
    @State private var answers: JSONDoc = [:]
    @State private var said: [(question: String, answer: String)] = []
    @State private var step: RuleQuestion?
    @State private var turn = 0
    @State private var failed = false
    @State private var typed = ""
    @State private var picked: [String] = []
    @State private var days: [Int] = []
    @State private var from = ""
    @State private var to = ""
    @State private var zone = "london"

    var body: some View {
        List {
            Section {
                ForEach(Array(said.enumerated()), id: \.offset) { _, line in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(line.question).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                        Text("You: \(line.answer)").textRole(.bodyM)
                    }
                }
            } header: { Text("\u{201C}\(sentence)\u{201D}") }
            if failed {
                ProblemLine(RuleQuestion.failed)
                Button("Try again") { turn += 1 }.frame(minHeight: Theme.minTap)
                form
            } else if let step { ask(step) } else { ProgressView("Working it out\u{2026}") }
        }
        .navigationTitle("Set up this rule")
        .smallTitle()
        .task(id: turn) { await next() }
    }

    @ViewBuilder private func ask(_ step: RuleQuestion) -> some View {
        switch step {
        case let .pick(question, key, options, other):
            let likely = options.filter(\.likely), rest = options.filter { !$0.likely }
            Section {
                Text(question).textRole(.bodyL)
                if likely.isEmpty, groups(rest) == [""] { choices(rest, question, key) }
            }
            if !likely.isEmpty { Section("Most likely") { choices(likely, question, key) } }
            if groups(rest) != [""] { ForEach(groups(rest), id: \.self) { g in Section(g) { choices(rest.filter { $0.group == g }, question, key) } } }
            else if !likely.isEmpty { Section("Others") { choices(rest, question, key) } }
            if let other { Section("None of these") { NavigationLink(other) { RuleKindList(add: add) } } }
        case let .number(question, unit, low, high, options):
            Section {
                Text(question).textRole(.bodyL)
                if options.isEmpty {
                    let problem = RuleQuestion.problem(typed, min: low, max: high)
                    TextField(unit, text: $typed).keys(.decimal).frame(minHeight: Theme.minTap)
                    if !typed.isEmpty, let problem { ProblemLine(problem) }
                    WideButton("Next", .main) { let v = typed.trimmingCharacters(in: .whitespaces); answer(question, "\(v) \(unit)", ["value": v]) }.disabled(problem != nil)
                } else {
                    ForEach(options, id: \.self) { v in
                        let words = Format.volume(v)
                        Button("\(words) \(unit)") { answer(question, "\(words) \(unit)", ["value": words]) }.frame(minHeight: Theme.minTap)
                    }
                }
            }
        case let .markets(question, options):
            Section {
                Text(question).textRole(.bodyL)
                Button("Every market") { answer(question, "Every market", ["symbols": [String]()]) }.frame(minHeight: Theme.minTap)
                ForEach(options, id: \.self) { m in
                    SwitchRow(marketName(m), isOn: Binding(get: { picked.contains(m) }, set: { if $0 { picked.append(m) } else { picked.removeAll { $0 == m } } }))
                }
                WideButton("Use these markets", .main) { answer(question, picked.joined(separator: ", "), ["symbols": picked]) }.disabled(picked.isEmpty)
            }
        case let .when(question):
            let chosen = RuleQuestion.when(days: days, from: from, to: to, zone: zone)
            let half = from.trimmingCharacters(in: .whitespaces).isEmpty != to.trimmingCharacters(in: .whitespaces).isEmpty
            Section {
                Text(question).textRole(.bodyL)
                Button("Always") { answer(question, "Always", ["days": [Int]()]) }.frame(minHeight: Theme.minTap)
                Button("Weekdays") { answer(question, "Weekdays", ["days": [1, 2, 3, 4, 5]]) }.frame(minHeight: Theme.minTap)
            }
            Section("Or pick days and hours") {
                Chips(options: RuleDraft.dayNames.enumerated().map { (value: $0.offset + 1, label: $0.element) }, picked: { days.contains($0) }) { d in
                    if days.contains(d) { days.removeAll { $0 == d } } else { days.append(d) }
                }
                TextField("From, like 8am", text: $from).autocorrectionDisabled().asTyped().frame(minHeight: Theme.minTap)
                TextField("To, like 5pm", text: $to).autocorrectionDisabled().asTyped().frame(minHeight: Theme.minTap)
                Picker("Clock", selection: $zone) { ForEach(RuleDraft.zones, id: \.value) { Text($0.label).tag($0.value) } }
                if half { ProblemLine("Fill in both times, or neither.") }
                WideButton("Use what I picked", .main) { answer(question, chosen.words, chosen.answers) }.disabled(half || (days.isEmpty && from.isEmpty))
            }
        case let .confirm(rule, words):
            Section {
                Text(words).textRole(.titleM)
                WideButton("Add this rule", .main) { add([rule]) }
                if let draft = RuleDraft.from(rule: rule) {
                    NavigationLink("Change it, or add a step") { RuleForm(draft: draft, isNew: true) { add([$0]) } }
                }
                Button("Start again", action: restart).frame(minHeight: Theme.minTap)
            } header: { Text("This is the rule that will be added") } footer: { Text("Nothing is saved until you add it.") }
        case let .refuse(message):
            Section {
                ProblemLine(message)
                Button("Start again", action: restart).frame(minHeight: Theme.minTap)
                form
            }
        }
    }

    private var form: some View { NavigationLink("Add it with the form") { RuleKindList(add: add) } }

    private func groups(_ options: [RuleQuestion.Option]) -> [String] {
        var out: [String] = []
        for o in options where !out.contains(o.group) { out.append(o.group) }
        return out
    }
    private func choices(_ options: [RuleQuestion.Option], _ question: String, _ key: String) -> some View {
        ForEach(options) { o in Button(o.label) { answer(question, o.label, [key: o.value]) }.frame(minHeight: Theme.minTap) }
    }

    private func answer(_ question: String, _ words: String, _ more: JSONDoc) {
        said.append((question: question, answer: words))
        answers.merge(more) { _, new in new }
        typed = ""; picked = []
        turn += 1
    }
    private func restart() { said = []; answers = [:]; days = []; from = ""; to = ""; typed = ""; picked = []; turn += 1 }

    private func next() async {
        step = nil; failed = false
        guard let client = model.client else { failed = true; return }
        do { let found = try await client.askAboutRule(sentence, answers: answers); if !Task.isCancelled { step = found } }
        catch { if !Task.isCancelled { failed = true } }
    }
}

/// Every kind of rule, each opening its form.
struct RuleKindList: View {
    var add: ([[String: Any]]) -> Void
    var body: some View {
        List { RuleKindSections(add: add) }.navigationTitle("Choose a kind of rule").smallTitle()
    }
}

struct RuleKindSections: View {
    var add: ([[String: Any]]) -> Void
    var body: some View {
        ForEach(RuleKind.groups, id: \.self) { group in
            Section(group) {
                ForEach(RuleKind.all.filter { $0.group == group }) { kind in
                    NavigationLink {
                        RuleForm(draft: RuleDraft(kind: kind.key), isNew: true) { add([$0]) }
                    } label: { Text(kind.label).textRole(.bodyL).frame(minHeight: Theme.minTap) }
                }
            }
        }
    }
}
