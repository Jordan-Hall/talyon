import DeskKit
import SwiftUI

// The pieces every admin page is made of.

/// The brand being managed and what the signed-in person may do in it.
struct AdminSeat {
    var desk: AdminDesk
    var powers: AdminPowers
    func can(_ power: String) -> Bool { powers.can(power) }
}

struct AdminPage<Content: View>: View {
    var title: String
    @ViewBuilder var content: () -> Content
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Space.l) { content() }
                .padding(Theme.Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hidesKeyboardOnScroll()
        .background(Theme.background)
        .navigationTitle(title)
        .smallTitle()
    }
}

/// Reads something, says what went wrong, and reads it again when asked.
struct AdminLoad<Value, Content: View>: View {
    @EnvironmentObject private var hub: HubModel
    /// Reads again when this changes.
    var key = ""
    var read: () async throws -> Value
    @ViewBuilder var content: (_ value: Value, _ again: @escaping () -> Void) -> Content
    @State private var value: Value?
    @State private var problem: String?
    @State private var turn = 0

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.l) {
            if let problem {
                ProblemLine(problem)
                WideButton("Try again") { turn += 1 }
            }
            if let value { content(value) { turn += 1 } } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
        }
        .task(id: "\(key)|\(turn)") {
            do {
                let got = try await read()
                guard !Task.isCancelled else { return }
                value = got; problem = nil
            } catch {
                if !Task.isCancelled { problem = HubWords.problem(error, brand: hub.brandName) }
            }
        }
    }
}

/// One change: asks first when it matters, runs once, and says how it went.
struct AdminAct: View {
    @EnvironmentObject private var hub: HubModel
    var title: String
    var kind = WideButton.Kind.plain
    /// Asked first; nil when nothing is lost by pressing it.
    var ask: String?
    var done = ""
    var run: () async throws -> Void
    @State private var asking = false
    @State private var busy = false
    @State private var problem: String?
    @State private var note: String?

    init(_ title: String, _ kind: WideButton.Kind = .plain, ask: String? = nil, done: String = "", run: @escaping () async throws -> Void) {
        self.title = title; self.kind = kind; self.ask = ask; self.done = done; self.run = run
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            WideButton(busy ? "One moment\u{2026}" : title, kind) { if ask == nil { go() } else { asking = true } }.disabled(busy)
            if let problem { ProblemLine(problem) }
            if let note { Text(note).textRole(.titleS) }
        }
        .confirmationDialog(title, isPresented: $asking, titleVisibility: .visible) {
            Button(title, role: kind == .danger ? .destructive : nil) { go() }
            Button("Not now", role: .cancel) {}
        } message: { Text(ask ?? "") }
    }

    private func go() {
        guard !busy else { return }
        busy = true; problem = nil; note = nil
        Task {
            do { try await run(); note = done.isEmpty ? nil : "\u{2713} \(done)" } catch { problem = HubWords.problem(error, brand: hub.brandName) }
            busy = false
        }
    }
}

struct AdminField: View {
    var label: String
    @Binding var text: String
    var hint: String?
    var keys: FieldKeys?
    var tall = false

    init(_ label: String, _ text: Binding<String>, hint: String? = nil, keys: FieldKeys? = nil, tall: Bool = false) {
        self.label = label; _text = text; self.hint = hint; self.keys = keys; self.tall = tall
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).textRole(.labelM).foregroundStyle(Theme.textMuted)
            if tall {
                TextField(label, text: $text, axis: .vertical).lineLimit(3...12).padding(.vertical, Theme.Space.s).fieldBox()
            } else if let keys {
                TextField(label, text: $text).keys(keys).asTyped().autocorrectionDisabled().fieldBox()
            } else {
                TextField(label, text: $text).fieldBox()
            }
            if let hint { Text(hint).textRole(.bodyS).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true) }
        }
    }
}

/// A row that opens a page.
struct AdminRow<Destination: View>: View {
    var title: String
    var line = ""
    @ViewBuilder var destination: () -> Destination
    var body: some View {
        NavigationLink(destination: destination) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).textRole(.titleM).foregroundStyle(Theme.text)
                    if !line.isEmpty { Text(line).textRole(.bodyS).foregroundStyle(Theme.textMuted).multilineTextAlignment(.leading) }
                }
                Spacer(minLength: Theme.Space.s)
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
            }
            .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// Fetches a file, then offers to open or send it.
struct AdminFile: View {
    var title: String
    var name: String
    var ask: String?
    var read: () async throws -> Data
    @State private var file: URL?

    var body: some View {
        if let file {
            ShareLink(item: file) { Label("Save or send \(name)", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
        } else {
            AdminAct(title, ask: ask) {
                let url = FileManager.default.temporaryDirectory.appendingPathComponent(name)
                try Device.writePrivate(try await read(), to: url)
                file = url
            }
        }
    }
}

/// A password the server made. It is shown this once.
struct NewPassword: View {
    var password: String
    var body: some View {
        Card("Temporary password", note: "Give it to them privately. It is shown only now.") {
            Text(password).font(.system(.title3, design: .monospaced)).textSelection(.enabled)
        }
    }
}

struct AdminEmpty: View {
    var words: String
    init(_ words: String) { self.words = words }
    var body: some View { Text(words).textRole(.bodyM).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true) }
}
