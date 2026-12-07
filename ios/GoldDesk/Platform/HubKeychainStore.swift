import DeskKit
import Foundation

/// The gd-hub refresh token, in the Keychain (this device only, readable
/// while unlocked). The access token is never stored anywhere.
final class HubKeychainStore: HubTokenStore {
    private let keychain = Keychain()
    private let key = "hubSession"

    func read() -> HubStoredSession? {
        guard let text = keychain.read(key) else { return nil }
        return try? JSONDecoder().decode(HubStoredSession.self, from: Data(text.utf8))
    }

    func write(_ session: HubStoredSession?) {
        guard let session, let data = try? JSONEncoder().encode(session) else {
            keychain.write(key, nil)
            return
        }
        keychain.write(key, String(decoding: data, as: UTF8.self))
    }
}
