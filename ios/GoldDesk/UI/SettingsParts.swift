import DeskKit
import SwiftUI

/// A settings page: "Search settings" at the top, then the page. Not lazy, so
/// any setting on it can be scrolled to.
struct SettingsPage<Content: View>: View {
    @EnvironmentObject private var router: Router
    @Environment(\.accessibilityReduceMotion) private var still
    var page: Page
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Space.l) {
                    SettingsSearch()
                    content()
                }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .hidesKeyboardOnScroll()
            .task(id: router.asks) { await show(proxy) }
        }
        .background(Theme.background)
    }

    /// Scrolls to the setting that was searched for and outlines it briefly.
    @MainActor private func show(_ proxy: ScrollViewProxy) async {
        guard let setting = router.take(for: page) else { return }
        // Once the page has slid in and has its size.
        try? await Task.sleep(nanoseconds: 450_000_000)
        withAnimation(still ? nil : .easeInOut(duration: 0.3)) { proxy.scrollTo(SettingMark.anchor(setting.id), anchor: .center) }
        router.lit = setting.id
        Device.say("Showing \(setting.label)")
        try? await Task.sleep(nanoseconds: 2_600_000_000)
        if router.lit == setting.id { router.lit = nil }
    }
}

/// Marks where a setting is on its page, for the search.
struct SettingMark: ViewModifier {
    @EnvironmentObject private var router: Router
    var id: String

    static func anchor(_ id: String) -> String { "setting:\(id)" }

    func body(content: Content) -> some View {
        content
            .overlay {
                if router.lit == id {
                    RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.accent, lineWidth: 3).padding(-4).allowsHitTesting(false)
                }
            }
            .id(SettingMark.anchor(id))
    }
}

extension View {
    /// `id` is one of `SettingsIndex.all`.
    func setting(_ id: String) -> some View { modifier(SettingMark(id: id)) }

    /// The box round a text field.
    func fieldBox() -> some View {
        textRole(.bodyL)
            .padding(.horizontal, Theme.Space.m)
            .frame(minHeight: Theme.minTap)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.control).fill(Theme.background))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
    }
}

struct SettingsSearch: View {
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var query = ""

    var body: some View {
        let found = SettingsIndex.find(query, viewer: hub.viewer)
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            HStack(spacing: Theme.Space.s) {
                Image(systemName: "magnifyingglass").foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                TextField("Search settings", text: $query).autocorrectionDisabled().asTyped()
                if !query.isEmpty { ClearButton { query = "" } }
            }
            .fieldBox()
            if !query.trimmingCharacters(in: .whitespaces).isEmpty {
                Card {
                    if found.isEmpty { Text(SettingsIndex.nothing(query)).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    ForEach(Array(found.enumerated()), id: \.offset) { _, row in
                        FoundRow(found: row) { query = ""; router.open(row) }
                    }
                }
            }
        }
    }
}

/// A titled group of related things.
struct Card<Content: View>: View {
    var title: String?
    var note: String?
    @ViewBuilder var content: () -> Content

    init(_ title: String? = nil, note: String? = nil, @ViewBuilder content: @escaping () -> Content) {
        self.title = title; self.note = note; self.content = content
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            if let title { Heading(title) }
            if let note { Text(note).textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}

/// A heading in the system serif. Never used for a number.
struct Heading: View {
    var text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.system(.title3, design: .serif, weight: .semibold)).accessibilityAddTraits(.isHeader)
    }
}

/// A full-width button.
struct WideButton: View {
    enum Kind { case main, plain, danger }
    var title: String
    var kind: Kind = .plain
    var action: () -> Void

    init(_ title: String, _ kind: Kind = .plain, action: @escaping () -> Void) {
        self.title = title; self.kind = kind; self.action = action
    }

    var body: some View {
        switch kind {
        case .main:
            Button(action: action) { label }.buttonStyle(.borderedProminent).tint(Theme.accent).foregroundStyle(Theme.onAccent)
        case .plain:
            Button(action: action) { label }.buttonStyle(.bordered)
        case .danger:
            Button(role: .destructive, action: action) { label }.buttonStyle(CardButtonStyle(destructive: true))
        }
    }
    private var label: some View {
        Text(title).textRole(.labelL).multilineTextAlignment(.center).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14)
            .padding(.vertical, kind == .danger ? 7 : 0)
            .contentShape(Rectangle())
    }
}

/// Something that went wrong, or needs care: a triangle and words.
struct ProblemLine: View {
    var text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        HStack(alignment: .top, spacing: Theme.Space.s) {
            ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, Theme.Space.xs)
            Text(text).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }
}

/// A switch with a line about what it does.
struct SwitchRow: View {
    var title: String
    var note: String?
    @Binding var isOn: Bool

    init(_ title: String, note: String? = nil, isOn: Binding<Bool>) { self.title = title; self.note = note; _isOn = isOn }

    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).textRole(.bodyL)
                if let note { Text(note).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
        }
        .frame(minHeight: Theme.minTap)
    }
}

/// One choice from more than fits a switch: a list, one tick.
struct ChoiceList<Value: Hashable>: View {
    var options: [(value: Value, label: String)]
    @Binding var selection: Value

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                let on = option.value == selection
                Button { selection = option.value } label: {
                    HStack {
                        Text(option.label).textRole(.bodyL).foregroundStyle(Theme.text)
                        Spacer()
                        if on { Image(systemName: "checkmark").foregroundStyle(Theme.accent).accessibilityHidden(true) }
                    }
                    .frame(minHeight: Theme.minTap)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}
