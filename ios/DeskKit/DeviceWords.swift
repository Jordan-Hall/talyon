import Foundation

/// What this app calls the machine it runs on. The screens are shared by the
/// iPhone and Mac apps, and a sentence has to be true on both.
public enum DeviceWords {
    #if os(macOS)
    public static let this = "this Mac", capital = "This Mac", press = "Click"
    /// The name of its group in Settings.
    public static let mine = "This Mac"
    #else
    public static let this = "this phone", capital = "This phone", press = "Tap"
    public static let mine = "This iPhone"
    #endif
}
