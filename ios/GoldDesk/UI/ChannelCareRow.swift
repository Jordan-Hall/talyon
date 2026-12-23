import DeskKit
import SwiftUI

/// What the engine says about each channel, and "Stop copying at a loss".
@MainActor
final class ChannelCare: ObservableObject {
    @Published private(set) var standings: [ChannelStanding] = []
    @Published private(set) var stops: [CopyStopStatus] = []
    @Published private(set) var busy = false
    @Published var problem: String?

    /// An older engine has neither: then nothing more is shown.
    func read(_ model: AppModel) async {
        guard let client = model.client else { standings = []; stops = []; return }
        let a = try? await client.standings(), b = try? await client.copyStops()
        guard model.client === client else { return }
        if let a { standings = a }
        if let b { stops = b }
    }

    func hold(_ model: AppModel, _ id: Int64, _ hold: Bool) { act(model) { [weak self] client in let next = try await client.holdChannel(id, hold); self?.standings = next } }
    func save(_ model: AppModel, _ id: Int64, _ stop: CopyStop) { act(model) { [weak self] client in let next = try await client.setCopyStop(id, stop); self?.stops = next } }
    func again(_ model: AppModel, _ id: Int64) { act(model) { [weak self] client in let next = try await client.copyAgain(id); self?.stops = next } }

    private func act(_ model: AppModel, _ work: @escaping @MainActor (DeskClient) async throws -> Void) {
        guard !busy, let client = model.client else { return }
        busy = true; problem = nil
        Task {
            do { try await work(client); Device.say("Saved") } catch { problem = "Not saved. \(model.describe(error))" }
            busy = false
        }
    }
}

struct ChannelCareRow: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject var care: ChannelCare
    var channel: Int64
    @State private var edit: CopyStop?

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            if let s = care.standings.first(where: { $0.id == channel }), let words = s.words {
                Text(words).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Theme.Space.s) {
                    if s.canHold { WideButton("Ask before placing") { care.hold(model, channel, true) } }
                    if s.canKeep { WideButton("Keep on Auto") { care.hold(model, channel, false) } }
                }
                .disabled(care.busy)
            }
            if let s = care.stops.first(where: { $0.id == channel }) {
                if let words = s.pausedWords() {
                    ProblemLine(words)
                    WideButton("Copy again") { care.again(model, channel) }.disabled(care.busy)
                }
                if let edit { form(edit, s) } else {
                    Button { edit = s.stop } label: {
                        HStack {
                            SettingsLinkLabel(title: "Stop copying at a loss", summary: [s.stop.summary(s.currency), s.progress()].compactMap { $0 }.joined(separator: " "))
                            Spacer()
                            Image(systemName: "chevron.down").font(.footnote).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    @ViewBuilder private func form(_ now: CopyStop, _ status: CopyStopStatus) -> some View {
        SwitchRow("Stop copying at a loss", note: "Counts this channel\u{2019}s own trades from when you save.", isOn: change(\.on, now))
        if now.on {
            ChoiceBar(options: [(value: false, label: "Money"), (value: true, label: "% of balance")], selection: change(\.percent, now))
            NumberRow(label: now.percent ? "Loss, % of the balance" : "Loss, \(status.currency)", value: now.amount) { edit?.amount = $0 }
            SwitchRow("Close its open trades too", note: "Off leaves them as they are at the broker.", isOn: change(\.closeTrades, now))
        }
        if let problem = now.problem { ProblemLine(problem) }
        HStack(spacing: Theme.Space.s) {
            WideButton("Cancel") { edit = nil }
            WideButton("Save", .main) { care.save(model, channel, now); edit = nil }.disabled(care.busy || now.problem != nil || now == status.stop)
        }
    }

    private func change<V>(_ path: WritableKeyPath<CopyStop, V>, _ now: CopyStop) -> Binding<V> {
        Binding(get: { now[keyPath: path] }, set: { edit?[keyPath: path] = $0 })
    }
}
