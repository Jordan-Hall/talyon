import DeskKit
import SwiftUI

/// Where the engine runs. v1 is the owner's desk over Tailscale; the in-app
/// engine runs only while the app is open, because iOS keeps nothing running
/// in the background the way Android's foreground service does.
struct ConnectView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @State private var token = ""
    @State private var password = ""
    @State private var bridgeToken = ""

    var body: some View {
        Form {
            Section {
                Text(model.brand.name).font(.largeTitle.weight(.semibold))
                Text("Connect to your desk to see trades, charts and signals.")
                    .font(.subheadline).foregroundStyle(Theme.textMuted)
            }
            .listRowBackground(Color.clear)

            // A customer of the brand may sign in before, or instead of,
            // connecting a desk. Hidden until the build or the user sets a hub.
            if hub.enabled {
                Section {
                    NavigationLink {
                        HubAccountView()
                    } label: {
                        SettingsLinkLabel(title: "\(hub.brandName) account",
                                          summary: hub.signedIn ? "Signed in as \(hub.email)" : "Sign in to receive signals from \(hub.brandName)")
                    }
                    if hub.signedIn {
                        NavigationLink {
                            HubSignalsPage()
                        } label: {
                            SettingsLinkLabel(title: "Signals from \(hub.brandName)", summary: hub.streamLine)
                        }
                    }
                }
            }

            Section("Engine") {
                ChoiceBar(options: [(value: ConnectionMode.desk, label: "My desk"), (value: ConnectionMode.inApp, label: "This phone")],
                          selection: $model.mode)
                    .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
            }

            if model.mode == .desk {
                Section {
                    TextField("Desk URL, e.g. 100.64.0.1:8791", text: $model.deskURL)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Pairing token", text: $token)
                } header: {
                    Text("Desk")
                } footer: {
                    Text("The desk's address on your tailnet and its CORE_TOKEN. This phone must be on Tailscale.")
                }
            } else {
                Section {
                    // Two separate ways to reach the broker; the owner picks
                    // one and the app never swaps in the other.
                    ChoiceBar(options: kinds.map { (value: $0.rawValue, label: $0.label) }, selection: $model.brokerKind)
                        .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
                    if let kind = BrokerKind(rawValue: model.brokerKind) {
                        Text(kind.explanation).font(.footnote).foregroundStyle(Theme.textMuted)
                    } else {
                        Text("Choose Native MT5 or MT5 web terminal.").font(.footnote).foregroundStyle(Theme.textMuted)
                    }
                    switch BrokerKind(rawValue: model.brokerKind) {
                    case .bridge? where model.brand.supportsTerminalBridge:
                        TextField("Bridge URL", text: $model.bridgeURL)
                            .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        SecureField("Bridge token", text: $bridgeToken)
                    case .native?:
                        if let bundle = model.nativeBundle {
                            LabeledContent("Account", value: "\(String(bundle.login)) \u{00B7} \(bundle.server)")
                            SecureField("MT5 password", text: $password)
                        } else {
                            Text("No connection profile yet. In your \(hub.brandName) account, choose Native MT5 for the account and tap Use on this phone.")
                                .font(.footnote)
                        }
                    case .webterm?:
                        TextField("MT5 login", text: $model.mtLogin).keyboardType(.numberPad)
                        TextField("Server", text: $model.mtServer).textInputAutocapitalization(.never).autocorrectionDisabled()
                        SecureField("MT5 password", text: $password)
                    default:
                        EmptyView()
                    }
                } header: {
                    Text("Broker")
                } footer: {
                    Text("The engine runs inside the app only while it is open. When you leave the app it stops placing trades, and stops fully before iOS suspends it. Stops and targets stay at the broker.")
                }
            }

            Section {
                Button {
                    save()
                    Task { await model.connect() }
                } label: {
                    HStack {
                        Text(model.connecting ? "Connecting…" : "Connect").fontWeight(.semibold)
                        Spacer()
                        if model.connecting { ProgressView() }
                    }
                }
                .disabled(model.connecting)
                if let error = model.lastError {
                    Text(error).font(.footnote).foregroundStyle(Theme.down)
                }
            }
        }
        .navigationTitle("Connect")
        .onAppear {
            token = model.deskToken
            password = model.mtPassword
            bridgeToken = model.bridgeToken
        }
    }

    private var kinds: [BrokerKind] {
        [.native, .webterm]
    }

    private func save() {
        model.deskToken = token.trimmingCharacters(in: .whitespacesAndNewlines)
        model.mtPassword = password
        model.bridgeToken = bridgeToken.trimmingCharacters(in: .whitespacesAndNewlines)
        // Native MT5 connects as the account its profile is bound to.
        if model.brokerKind == BrokerKind.native.rawValue, let bundle = model.nativeBundle {
            model.mtLogin = String(bundle.login)
            model.mtServer = bundle.server
        }
    }
}
