import SwiftUI

/// A forgotten password: a code by email, then the new password. It does not
/// sign in; the next sign-in still asks for any second step.
struct HubForgotPasswordView: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.dismiss) private var dismiss
    @State var email: String
    @State private var sent = false
    @State private var code = ""
    @State private var password = ""
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        List {
            Section {
                if !sent {
                    Text("We'll email you a code to set a new password.").textRole(.bodyM)
                    TextField("Email", text: $email)
                        .keyboardType(.emailAddress).textContentType(.username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                } else {
                    Text("If \(email) has a \(hub.brandName) login, a code is on its way. It works for 20 minutes.").textRole(.bodyM)
                    TextField("Code from the email", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                    SecureField("New password", text: $password).textContentType(.newPassword)
                }
                Button {
                    busy = true
                    Task {
                        if !sent {
                            problem = await hub.forgot(email: email)
                            if problem == nil { sent = true }
                        } else {
                            problem = await hub.reset(email: email, code: code, password: password)
                            if problem == nil { dismiss() }
                        }
                        busy = false
                    }
                } label: {
                    Text(busy ? "One moment…" : (sent ? "Set new password" : "Email me a code"))
                        .textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(Theme.onAccent)
                .disabled(busy || email.isEmpty || (sent && (code.isEmpty || password.count < 10)))
                if let problem {
                    Text(problem).textRole(.bodyM).foregroundStyle(Theme.caution)
                }
            } footer: {
                Text(sent ? "At least 10 characters. Every device is signed out once it changes." : "This is your \(hub.brandName) login, not your MT5 password.")
            }
        }
        .navigationTitle("Reset your password")
    }
}
