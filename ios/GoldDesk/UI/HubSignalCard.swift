import DeskKit
import SwiftUI

/// A signal from the brand's gd-hub, drawn like the desk's signal card
/// (docs/DESIGN.md, Signal card): direction and where it came from, the
/// sentence, the stop and targets, then the channel's own words. There is no
/// Place trade: the hub hands signals out, it does not trade them.
struct HubSignalCard: View {
    var signal: HubSignal
    var brand: String

    var body: some View {
        let words = HubWords.signal(signal)
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            HStack(spacing: Theme.Space.s) {
                if signal.kind == "call", let side = signal.call?.side {
                    DirectionTag(wire: side)
                }
                Text(HubWords.source(signal, brand: brand)).textRole(.labelL).foregroundStyle(Theme.textMuted).lineLimit(1)
                Spacer()
                Text(Format.brokerTime(signal.atMs / 1000, offsetSeconds: Int64(TimeZone.current.secondsFromGMT()))).textRole(.labelM).foregroundStyle(Theme.textMuted)
            }
            Text(words.head).textRole(.titleL)
            HStack(alignment: .top, spacing: Theme.Space.s) {
                if signal.voice || (signal.kind == "call" && signal.call?.stop == nil) {
                    ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, Theme.Space.xs)
                }
                Text(words.detail + (signal.voice ? " \u{00B7} from a voice note; check the numbers" : ""))
                    .textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
            QuotedMessage(title: "The channel said", text: signal.text)
        }
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}

/// The hub's signals as a list: in the Signals inbox, and on its own for a
/// phone signed in to the brand without a desk.
struct HubSignalsSection: View {
    @EnvironmentObject private var hub: HubModel

    var body: some View {
        if hub.signedIn {
            Text("From \(hub.brandName)").textRole(.titleS).foregroundStyle(Theme.textMuted).padding(.top, Theme.Space.s)
            if hub.feed.items.isEmpty {
                EmptyCard(title: "Nothing from \(hub.brandName) yet",
                          message: "Signals from the channels \(hub.brandName) gives you show here the moment they are posted, while the app is open.")
            }
            ForEach(hub.feed.items) { s in
                HubSignalCard(signal: s, brand: hub.brandName)
            }
        }
    }
}

struct HubSignalsPage: View {
    @EnvironmentObject private var hub: HubModel

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Theme.Space.m) {
                Text("Signals: \(hub.streamLine)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                HubSignalsSection()
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .navigationTitle("Signals")
        .refreshable { await hub.catchUp() }
    }
}
