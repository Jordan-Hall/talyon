import Foundation
import LocalAuthentication
import Security

/// Native macOS security:
/// - Touch ID / Apple Watch confirmation (`LAContext`) before arming live broker writes.
/// - macOS Keychain storage for broker tokens and Hub credentials.
enum TouchIDGate {
    private static let service = "org.kedge.desktop.secrets"

    static func verifyForArm() async -> (Bool, String) {
        let context = LAContext()
        var err: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &err) else {
            return (false, err?.localizedDescription ?? "macOS authentication unavailable")
        }
        do {
            let ok = try await context.evaluatePolicy(
                .deviceOwnerAuthentication,
                localizedReason: "Confirm your identity to arm live order execution in Kedge."
            )
            return (ok, ok ? "Verified via Touch ID / macOS" : "Authentication cancelled")
        } catch {
            return (false, error.localizedDescription)
        }
    }

    static func saveSecret(account: String, value: String) -> Bool {
        guard let data = value.data(using: .utf8) else { return false }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(query as CFDictionary)
        var attrs = query
        attrs[kSecValueData as String] = data
        return SecItemAdd(attrs as CFDictionary, nil) == errSecSuccess
    }

    static func readSecret(account: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }
}
