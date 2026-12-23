import DeskKit
import SwiftUI

/// The MT5 accounts this person's other devices trade now, each with a way to
/// ask that device to stop. Nothing is shown when there are none.
struct ArmedElsewhereCard: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @State private var armed: [ArmedDevice] = []
    @State private var note: String?
    @State private var problem: String?
    @State private var asking: String?

    var body: some View {
        VStack(spacing: 0) {
            if !armed.isEmpty || note != nil {
                Card("Trading on your other devices") {
                    ForEach(armed) { a in
                        HStack(spacing: Theme.Space.m) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(String(a.account.login)).textRole(.titleS)
                                Text(a.words).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer(minLength: 0)
                            Button(a.disarming || asking == a.id ? "Disarming\u{2026}" : "Disarm") { disarm(a) }
                                .buttonStyle(.bordered).frame(minHeight: Theme.minTap)
                                .disabled(a.disarming || asking != nil)
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                    if armed.contains(where: \.disarming) {
                        Text("If it does not disarm within two minutes, that device is offline or needs the latest app.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    if let note { Text(note).textRole(.bodyM) }
                    if let problem { ProblemLine(problem) }
                }
            }
        }
        .task(id: hub.signedIn) {
            guard hub.signedIn else { armed = []; return }
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: armed.contains(where: \.disarming) ? 3_000_000_000 : 15_000_000_000)
            }
        }
    }

    private func load() async {
        guard let client = hub.client, let all = try? await client.armedDevices(device: model.leaseDevice) else { return }
        armed = all.filter { !$0.mine }
    }

    private func disarm(_ a: ArmedDevice) {
        guard let client = hub.client else { return }
        asking = a.id
        problem = nil
        Task {
            do {
                note = try await client.askToDisarm(a.account)
                    ? "Asked \(a.device) to disarm \(a.account.login). Stops at the broker still hold."
                    : "\(a.device) is not trading \(a.account.login) any more."
                await load()
            } catch { problem = HubWords.problem(error, brand: hub.brandName) }
            asking = nil
        }
    }
}
