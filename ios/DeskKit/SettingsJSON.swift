import Foundation

/// Edits made on the engine's settings document itself.
///
/// `SignalChannel` models what the app shows, not everything the engine keeps
/// (a channel's exit policy, layering, the auto-cull and more are not in it).
/// Decoding the settings and encoding them back would reset every one of
/// those, which is how a mode change once wiped every channel's trading rules
/// on Android. So each write here changes the one key it means to and passes
/// the rest through as it came.
public enum SettingsJSON {
    /// The settings document with one channel's mode changed.
    public static func settingChannelMode(_ settings: Data, channelId: Int64, mode: ChannelMode) throws -> Data {
        guard var document = try JSONSerialization.jsonObject(with: settings) as? [String: Any] else {
            throw ConnectionProblem("The engine sent settings this app cannot read. Nothing was changed.")
        }
        guard var channels = document["signal_channels"] as? [[String: Any]] else {
            throw ConnectionProblem("The engine lists no channels. Nothing was changed.")
        }
        guard let index = channels.firstIndex(where: { ($0["id"] as? NSNumber)?.int64Value == channelId }) else {
            throw ConnectionProblem("This channel is no longer in the engine's settings. Refresh and try again.")
        }
        channels[index]["mode"] = mode.rawValue
        document["signal_channels"] = channels
        return try JSONSerialization.data(withJSONObject: document, options: [.sortedKeys])
    }
}
