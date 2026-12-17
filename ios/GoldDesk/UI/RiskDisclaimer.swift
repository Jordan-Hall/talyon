import SwiftUI

/// The risk and liability disclaimer, word for word the same as the web
/// (web/src/legal/disclaimer.ts) and Android (RiskDisclaimer.kt). Change all
/// three together and bump `version` so everyone is asked to accept it again.
enum RiskDisclaimer {
    static let version = 1
    static let key = "risk_disclaimer_accepted"
    static let title = "Use at your own risk"

    static func paragraphs(_ brand: String) -> [String] {
        [
            "\(brand) is software provided \"as is\" and \"as available\", without any warranty of any kind, express or implied, including that it is accurate, reliable, available, fit for any purpose or free of errors.",
            "Trading leveraged products such as CFDs, forex, metals, indices and crypto carries a high risk of losing money quickly. You can lose all of the money in your account. Only trade with money you can afford to lose.",
            "The software can contain bugs, faults and delays, including in automatic trading, signal copying, strategies, protections (stop loss, take profit, breakeven, trailing, close in profit, loss limits), prices, charts and the connection to your broker. Orders can be placed, changed, closed or missed in ways you did not intend, and protections can fail to act.",
            "Signals, strategies, backtests, statistics and everything else shown are not financial advice or a recommendation. Signals come from third-party providers. Past and simulated results do not guarantee future results.",
            "You alone are responsible for every trade on your account, whether you placed it or a signal, strategy or the software placed it, and for checking your positions with your broker.",
            "To the fullest extent permitted by law, \(brand), its owners, white-label partners, signal providers and developers accept no liability for any loss or damage of any kind, including trading losses and lost profits, and including losses caused by bugs, errors, outages, delays, wrong data, or the software acting or failing to act, however caused and even if told it could happen. Nothing here limits liability that cannot be limited by law.",
            "By using \(brand) you confirm that you have read, understood and accept this.",
        ]
    }
}

struct RiskDisclaimerText: View {
    let brand: String
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(RiskDisclaimer.title.uppercased()).font(.title2.weight(.bold)).foregroundStyle(.red)
            ForEach(RiskDisclaimer.paragraphs(brand), id: \.self) { Text($0).font(.body) }
        }
    }
}

/// Full screen, cannot be skipped: the app opens only after this is accepted.
struct RiskDisclaimerGate: View {
    let brand: String
    let onAccept: () -> Void
    @State private var ticked = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                RiskDisclaimerText(brand: brand)
                Toggle("I have read and accept this. I use \(brand) at my own risk.", isOn: $ticked).font(.body.weight(.semibold))
                Button("Accept and continue", action: onAccept)
                    .buttonStyle(.borderedProminent)
                    .frame(maxWidth: .infinity)
                    .disabled(!ticked)
            }
            .padding(24)
        }
    }
}
