import DeskKit
import SwiftUI

/// What is on the chart, and everything that can be: each study and script is
/// added, hidden, changed and removed here.
struct StudiesSheet: View {
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var feed: ChartFeed
    @State private var query = ""
    @State private var problem: String?
    @State private var busy: String?
    @State private var removing: ChartScript?
    @State private var uninstalling: ChartDesk.Installed?

    /// The engine has these too, but the app's own can be set in more ways.
    private static let ours: Set<String> = ["ema", "sma", "bb", "vwap", "supertrend", "rsi", "macd", "atr"]

    private static func kind(_ item: LocalPineEngine.StudyCatalogItem) -> String {
        #if os(iOS)
        return item.category
        #else
        return item.group
        #endif
    }

    private var live: LiveChart { desk.live }
    private var asked: String { query.trimmingCharacters(in: .whitespaces).lowercased() }
    private func fits(_ name: String) -> Bool { asked.isEmpty || name.lowercased().contains(asked) }

    var body: some View {
        NavigationStack {
            List {
                if let problem { ProblemLine(problem) }
                onChart
                volume
                add
                scripts
            }
            .findField($query, prompt: "Search studies and scripts")
            .navigationTitle("Studies and scripts")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .confirmationDialog("Delete this script?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { script in
            Button("Delete", role: .destructive) { desk.change { live in live.shelf.removeAll { $0.id == script.id }; live.scripts.removeAll { $0.id == script.id } } }
            Button("Keep it", role: .cancel) {}
        } message: { Text("\($0.title) and its code go from every device you are signed in on.") }
        .confirmationDialog("Uninstall this script?", isPresented: Binding(get: { uninstalling != nil }, set: { if !$0 { uninstalling = nil } }), titleVisibility: .visible, presenting: uninstalling) { script in
            Button("Uninstall", role: .destructive) { install(script.number, false) }
            Button("Keep it", role: .cancel) {}
        } message: { Text("\($0.title) comes off your charts. You can install it again from the marketplace.") }
    }

    // MARK: - on the chart

    private var onChart: some View {
        Section("On the chart") {
            ForEach(OwnStudies.overlays.filter { live.overlays.contains($0) }, id: \.self) { key in
                row(key, live.settings.name(key), remove: { $0.overlays.remove(key) }) { settings(key) }
            }
            if !live.pane.isEmpty {
                row(live.pane, live.settings.name(live.pane), remove: { $0.studyBoxes[$0.pane] = nil; $0.pane = "" }) { settings(live.pane) }
            }
            ForEach(live.studies, id: \.self) { key in
                row(key, item(key)?.name ?? live.settings.name(key), remove: { chart in chart.studies.removeAll { $0 == key }; chart.studyBoxes[key] = nil }) { settings(key) }
            }
            ForEach(live.scripts) { script in
                row("script:\(script.id)", script.title, remove: { $0.takeOff(script: script.id) }) { inputs("script:\(script.id)", script.title) }
            }
            ForEach(desk.installed) { script in
                row("script:\(script.id)", script.title, remove: nil, uninstall: { uninstalling = script }) { inputs("script:\(script.id)", script.title) }
            }
            if live.overlays.isEmpty && live.pane.isEmpty && live.studies.isEmpty && live.scripts.isEmpty && desk.installed.isEmpty {
                Text("Only candles. Add a study below.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
        }
    }

    private func item(_ key: String) -> LocalPineEngine.StudyCatalogItem? { desk.catalogue.first { $0.id == key } }
    private func drawn(_ key: String) -> DrawnStudy? { feed.studies.first { $0.id == key } }

    private func row<Settings: View>(_ key: String, _ name: String, remove: ((inout LiveChart) -> Void)?, uninstall: (() -> Void)? = nil,
                                     @ViewBuilder settings: () -> Settings) -> some View {
        let shown = live.draws(key)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                NavigationLink { settings() } label: {
                    Text(name).textRole(.bodyL).foregroundStyle(shown ? Theme.text : Theme.textMuted).frame(minHeight: Theme.minTap)
                }
                .accessibilityHint("Opens its settings")
                icon(shown ? "eye" : "eye.slash", shown ? "Hide \(name)" : "Show \(name)") {
                    desk.change { if shown { _ = $0.hidden.insert(key) } else { _ = $0.hidden.remove(key) } }
                }
                icon("xmark", uninstall == nil ? "Take \(name) off the chart" : "Uninstall \(name)") {
                    if let uninstall { uninstall() } else if let remove { desk.change { remove(&$0); $0.hidden.remove(key) } }
                }
            }
            if !shown { Text("Hidden").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            if shown, let words = drawn(key)?.problem { ProblemLine("Not drawn: \(words)") }
        }
    }

    private func icon(_ image: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: image).frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle()) }
            .buttonStyle(.borderless)
            .foregroundStyle(Theme.textMuted)
            .accessibilityLabel(label)
    }

    private func settings(_ key: String) -> some View {
        StudySettingsView(feed: feed, key: key, name: item(key)?.name ?? live.settings.name(key),
                          usual: Self.ours.contains(key) || OwnStudies.overlays.contains(key) ? nil : item(key)?.usual,
                          inPane: OwnStudies.panes.contains(key) || item(key)?.overlay == false && live.studies.contains(key))
    }
    private func inputs(_ key: String, _ name: String) -> some View {
        ScriptInputsView(key: key, name: name, inputs: drawn(key)?.inputs ?? [])
    }

    // MARK: - volume

    private var volume: some View {
        Section("Volume") {
            ForEach([("bottom", "Along the bottom"), ("right", "By price, on the right"), ("left", "By price, on the left"), ("off", "Off")], id: \.0) { value, label in
                let on = live.volume == value
                Button { desk.change { $0.volume = value; $0.hidden.remove("volume") } } label: {
                    HStack {
                        Text(label).textRole(.bodyL).foregroundStyle(Theme.text)
                        Spacer()
                        if on { Image(systemName: "checkmark").foregroundStyle(Theme.accent).accessibilityHidden(true) }
                    }
                    .frame(minHeight: Theme.minTap)
                }
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            if live.volume == "bottom" {
                Text("Drag its name on the chart to move it. Press the name to change its size.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
        }
    }

    // MARK: - adding

    @ViewBuilder private var add: some View {
        let own = (OwnStudies.overlays.filter { !live.overlays.contains($0) } + OwnStudies.panes.filter { live.pane != $0 }).filter { fits(live.settings.name($0)) }
        let more = desk.catalogue.filter { $0.listed && !Self.ours.contains($0.id) && !live.studies.contains($0.id) && fits("\($0.name) \(Self.kind($0))") }
        if !own.isEmpty || !more.isEmpty {
            Section("Add a study") {
                ForEach(own, id: \.self) { key in
                    plus(live.settings.name(key), OwnStudies.panes.contains(key) ? "In a pane of its own" : "On the candles") {
                        desk.change { chart in
                            chart.hidden.remove(key)
                            if OwnStudies.panes.contains(key) { chart.pane = key } else { chart.overlays.insert(key) }
                        }
                    }
                }
                ForEach(more) { study in
                    plus(study.name, study.overlay ? "On the candles" : "In a pane of its own") {
                        desk.change { $0.hidden.remove(study.id); $0.studies.append(study.id) }
                    }
                }
            }
        }
    }

    private func plus(_ name: String, _ about: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).textRole(.bodyL).foregroundStyle(Theme.text)
                    Text(about).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                Spacer()
                Image(systemName: "plus").accessibilityHidden(true)
            }
            .frame(minHeight: Theme.minTap)
        }
        .accessibilityLabel("Add \(name)")
    }

    private var scripts: some View {
        Section("Scripts") {
            ForEach(live.shelf.filter { fits($0.title) }) { script in
                HStack(spacing: 0) {
                    plus(script.title, "Yours, not on the chart") { desk.change { $0.putOn(script) } }.buttonStyle(.borderless)
                    icon("trash", "Delete \(script.title)") { removing = script }
                }
            }
            Button { dismiss(); router.open(.pine) } label: { Text("Write a script in Pine Studio").frame(minHeight: Theme.minTap) }
            Button { dismiss(); router.open(.marketplace) } label: { Text("Find scripts in the marketplace").frame(minHeight: Theme.minTap) }
        }
        .disabled(busy != nil)
    }

    private func install(_ id: Int64, _ on: Bool) {
        busy = "\(id)"
        Task { problem = await desk.install(id, on: on); busy = nil }
    }
}

/// Lengths and widths of one study, and where it sits.
struct StudySettingsView: View {
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    var key: String
    var name: String
    var usual: [String: SettingValue]?
    var inPane: Bool
    @State private var problem: String?

    var body: some View {
        let fields = desk.live.settings.fields(key, usual: usual)
        List {
            if fields.isEmpty { Text("There is nothing to set on this one.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(fields) { field in
                switch field.value {
                case let .number(now): NumberRow(label: field.label, value: now) { set(field, .number($0)) }
                case let .on(now): SwitchRow(field.label, isOn: Binding(get: { now }, set: { set(field, .on($0)) }))
                case let .text(now):
                    Picker(field.label, selection: Binding(get: { now }, set: { set(field, .text($0)) })) {
                        ForEach(field.options, id: \.self) { Text($0.capitalized).tag($0) }
                    }
                    .frame(minHeight: Theme.minTap)
                }
            }
            if let problem { ProblemLine(problem) }
            if fields.contains(where: { $0.value != $0.usual }) {
                Button("Back to the usual settings") { desk.change { $0.settings = $0.settings.reset(key, usual: usual) } }.frame(minHeight: Theme.minTap)
            }
            if inPane { PlaceSection(key: key) }
        }
        .navigationTitle(name)
        .smallTitle()
    }

    private func set(_ field: StudySettings.Field, _ value: SettingValue) {
        guard let next = desk.live.settings.setting(key, field.name, to: value, usual: usual) else {
            problem = field.fraction ? "\(field.label): use a number above 0, up to 100." : "\(field.label): use a whole number from 1 to 500."
            return
        }
        problem = next.clash(key, on: desk.live.overlays)
        if problem == nil { desk.change { $0.settings = next } }
    }
}

/// A pane of its own under the candles, or a box on them.
struct PlaceSection: View {
    @EnvironmentObject private var desk: ChartDesk
    var key: String

    var body: some View {
        Section {
            ChoiceBar(options: [(value: false, label: "Own pane"), (value: true, label: "On the chart")],
                      selection: Binding(get: { desk.live.studyBoxes[key] != nil }, set: { on in
                desk.change { $0.studyBoxes[key] = on ? ($0.studyBoxes[key] ?? ChartBox.first($0.studyBoxes.count)) : nil }
            }))
        } header: { Text("Where it sits") } footer: { Text("On the chart, drag its name to move it. Press the name to change its size.") }
    }
}

/// The settings a script asks for.
struct ScriptInputsView: View {
    @EnvironmentObject private var desk: ChartDesk
    @Environment(\.dismiss) private var dismiss
    /// "script:<id>".
    var key: String
    var name: String
    var inputs: [ScriptInput]
    @State private var changed: [String: Any] = [:]
    @State private var problem: String?
    @State private var busy = false

    private var id: String { String(key.dropFirst("script:".count)) }

    var body: some View {
        List {
            if inputs.isEmpty { Text("This script has nothing to set.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(inputs) { input in row(input) }
            if !inputs.isEmpty { WideButton(busy ? "Saving\u{2026}" : "Use these", .main) { save() }.disabled(changed.isEmpty || busy) }
            if let problem { ProblemLine(problem) }
        }
        .navigationTitle(name)
        .smallTitle()
    }

    @ViewBuilder private func row(_ input: ScriptInput) -> some View {
        let now = changed[input.name] ?? input.value
        if input.isSwitch {
            SwitchRow(input.name, isOn: Binding(get: { RawJSON.bool(now) ?? (now as? Bool) ?? false }, set: { changed[input.name] = $0 }))
        } else if !input.options.isEmpty {
            Picker(input.name, selection: Binding(get: { (now as? String) ?? "" }, set: { changed[input.name] = $0 })) {
                ForEach(input.options, id: \.self) { Text($0).tag($0) }
            }
        } else if input.isNumber {
            NumberRow(label: input.name, value: RawJSON.number(now) ?? (now as? Double) ?? 0) { changed[input.name] = RawJSON.wire($0) }
        } else {
            LabeledContent(input.name) {
                TextField("Text", text: Binding(get: { (now as? String) ?? "" }, set: { changed[input.name] = $0 })).multilineTextAlignment(.trailing)
            }
            .frame(minHeight: Theme.minTap)
        }
    }

    private func save() {
        let edits = changed
        if let script = desk.installed.first(where: { $0.id == id }) {
            busy = true
            Task {
                problem = await desk.setInputs(script, script.inputs.merging(edits) { _, new in new })
                busy = false
                if problem == nil { dismiss() }
            }
            return
        }
        desk.change { live in
            guard let i = live.scripts.firstIndex(where: { $0.id == id }) else { return }
            live.scripts[i].inputs = live.scripts[i].inputs.merging(edits) { _, new in new }
        }
        dismiss()
    }
}
