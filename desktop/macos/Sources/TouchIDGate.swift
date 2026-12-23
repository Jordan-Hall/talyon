import LocalAuthentication

/// Touch ID, Apple Watch or the Mac's password before arming: an unlocked Mac
/// alone must not be enough to let money move.
enum TouchIDGate {
    static func verifyForArm() async -> (ok: Bool, problem: String?) {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            return (false, "This Mac cannot confirm it is you. Set a password for your Mac account, then arm again.")
        }
        do {
            let ok = try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "arm this trading account")
            return (ok, ok ? nil : "Not armed: this Mac did not confirm it is you.")
        } catch {
            return (false, "Not armed: this Mac did not confirm it is you.")
        }
    }
}
