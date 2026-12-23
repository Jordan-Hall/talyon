import DeskKit
import SwiftUI
import UserNotifications
#if os(iOS)
import UIKit
typealias PlatformColor = UIColor
typealias PlatformFont = UIFont
typealias PlatformImage = UIImage
#else
import AppKit
typealias PlatformColor = NSColor
typealias PlatformFont = NSFont
typealias PlatformImage = NSImage
#endif

// The iPhone and Mac apps share their screens. Everything one of them does not
// have goes through here, so the screens themselves say it once.

extension PlatformColor {
    /// A colour from 0xRRGGBB.
    convenience init(rgb: RGBHex) {
        let r = CGFloat((rgb >> 16) & 0xFF) / 255, g = CGFloat((rgb >> 8) & 0xFF) / 255, b = CGFloat(rgb & 0xFF) / 255
        #if os(iOS)
        self.init(red: r, green: g, blue: b, alpha: 1)
        #else
        self.init(srgbRed: r, green: g, blue: b, alpha: 1)
        #endif
    }
}

extension Color {
    init(platform: PlatformColor) {
        #if os(iOS)
        self.init(uiColor: platform)
        #else
        self.init(nsColor: platform)
        #endif
    }

    /// A colour picked again whenever the theme changes.
    init(themed pick: @escaping (_ dark: Bool) -> RGBHex) {
        #if os(iOS)
        self.init(uiColor: UIColor { UIColor(rgb: pick($0.userInterfaceStyle == .dark)) })
        #else
        self.init(nsColor: NSColor(name: nil) { NSColor(rgb: pick($0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua)) })
        #endif
    }

    #if os(iOS)
    static let panelFill = Color(.secondarySystemBackground)
    static let tileFill = Color(.tertiarySystemBackground)
    #else
    static let panelFill = Theme.surface
    static let tileFill = Theme.surfaceRaised
    #endif
}

extension Image {
    init(platform: PlatformImage) {
        #if os(iOS)
        self.init(uiImage: platform)
        #else
        self.init(nsImage: platform)
        #endif
    }
}

extension UNAuthorizationStatus {
    var allowsAlerts: Bool {
        #if os(iOS)
        return [.authorized, .provisional, .ephemeral].contains(self)
        #else
        return [.authorized, .provisional].contains(self)
        #endif
    }
}

extension ScenePhase {
    /// A Mac window beside another app is still being watched.
    var showsCharts: Bool {
        #if os(iOS)
        return self == .active
        #else
        return self != .background
        #endif
    }
}

@MainActor
enum Device {
    #if os(iOS)
    static let engineName = "ios"
    static let notificationSettings = "iOS Settings"
    static let updateWords = "Updates come through TestFlight or the App Store."
    static let engineWords = "It runs while the app is open. When you leave the app it stops placing trades. Stops and targets stay at your broker."
    static let newsWords = "The app has to be open: iOS may pause it in the background."
    static var isActive: Bool { UIApplication.shared.applicationState == .active }
    static func signInLabel(_ brand: String) -> String { "\(UIDevice.current.model) (\(brand) iOS)" }
    #else
    static let engineName = "mac"
    static let notificationSettings = "System Settings"
    static let updateWords = "The update is checked against its fingerprint before it is installed, and the app opens again by itself."
    static let engineWords = "It runs while the app is open, also when its windows are closed or behind others. Quitting stops it. While this Mac sleeps nothing is watched. Stops and targets stay at your broker."
    static let newsWords = "The app has to be open."
    static let isActive = true
    static func signInLabel(_ brand: String) -> String { "Mac (\(brand) macOS)" }
    /// Keeps macOS from slowing the engine down while no window is in front.
    private static var activity: NSObjectProtocol?
    #endif

    static func engineRuns(_ on: Bool) {
        #if os(macOS)
        if on, activity == nil {
            activity = ProcessInfo.processInfo.beginActivity(options: .userInitiatedAllowingIdleSystemSleep, reason: "Watching open trades")
        } else if !on, let now = activity {
            ProcessInfo.processInfo.endActivity(now)
            activity = nil
        }
        #endif
    }

    static func say(_ words: String) {
        #if os(iOS)
        UIAccessibility.post(notification: .announcement, argument: words)
        #else
        guard let window = NSApp.keyWindow else { return }
        NSAccessibility.post(element: window, notification: .announcementRequested,
                             userInfo: [.announcement: words, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
        #endif
    }

    static var clipboard: String? {
        #if os(iOS)
        return UIPasteboard.general.string
        #else
        return NSPasteboard.general.string(forType: .string)
        #endif
    }

    static func copy(_ text: String) {
        #if os(iOS)
        UIPasteboard.general.string = text
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }

    /// Stays on this device and does not stay long; clipboard managers are asked to skip it.
    static func copySecret(_ text: String) {
        #if os(iOS)
        UIPasteboard.general.setItems([["public.utf8-plain-text": text]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(300)])
        #else
        let board = NSPasteboard.general
        board.clearContents()
        board.setString(text, forType: .string)
        board.setString("", forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
        #endif
    }

    static func writePrivate(_ data: Data, to url: URL) throws {
        #if os(iOS)
        try data.write(to: url, options: [.atomic, .completeFileProtection])
        #else
        try data.write(to: url, options: .atomic)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        #endif
    }
}

/// Which keyboard a field asks for. A Mac has only the one.
enum FieldKeys {
    case whole, decimal, address, email, letters, times

    #if os(iOS)
    var keyboard: UIKeyboardType {
        switch self {
        case .whole: return .numberPad
        case .decimal: return .decimalPad
        case .address: return .URL
        case .email: return .emailAddress
        case .letters: return .asciiCapable
        case .times: return .numbersAndPunctuation
        }
    }
    #endif
}

/// What a field is for, so a saved password can be offered.
enum FieldKind {
    case name, username, password, newPassword, code

    #if os(iOS)
    var content: UITextContentType {
        switch self {
        case .name: return .name
        case .username: return .username
        case .password: return .password
        case .newPassword: return .newPassword
        case .code: return .oneTimeCode
        }
    }
    #else
    var content: NSTextContentType? {
        switch self {
        case .username: return .username
        case .password: return .password
        case .code: return .oneTimeCode
        case .name, .newPassword: return nil
        }
    }
    #endif
}

extension View {
    func keys(_ keys: FieldKeys) -> some View {
        #if os(iOS)
        return keyboardType(keys.keyboard)
        #else
        return self
        #endif
    }

    func holds(_ kind: FieldKind) -> some View { textContentType(kind.content) }

    func asTyped() -> some View {
        #if os(iOS)
        return textInputAutocapitalization(.never)
        #else
        return self
        #endif
    }

    func allCapitals() -> some View {
        #if os(iOS)
        return textInputAutocapitalization(.characters)
        #else
        return self
        #endif
    }

    func smallTitle() -> some View {
        #if os(iOS)
        return navigationBarTitleDisplayMode(.inline)
        #else
        return self
        #endif
    }

    func hidesKeyboardOnScroll() -> some View {
        #if os(iOS)
        return scrollDismissesKeyboard(.interactively)
        #else
        return self
        #endif
    }

    /// A search field that is always on show.
    func findField(_ text: Binding<String>, prompt: String) -> some View {
        #if os(iOS)
        return searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
        #else
        return searchable(text: text, prompt: prompt)
        #endif
    }

    func longPicker() -> some View {
        #if os(iOS)
        return pickerStyle(.navigationLink)
        #else
        return pickerStyle(.menu)
        #endif
    }

    /// The look the shared screens are drawn for. The Mac's own buttons,
    /// ticks and field boxes would sit inside ours.
    func sharedLook() -> some View {
        #if os(iOS)
        return self
        #else
        return buttonStyle(.borderless).textFieldStyle(.plain).toggleStyle(.switch).formStyle(.grouped).tint(Theme.accent)
        #endif
    }

    /// A Mac sheet is only as big as it is told to be.
    func sheetRoom(width: CGFloat = 520, height: CGFloat = 600) -> some View {
        #if os(iOS)
        return self
        #else
        return frame(minWidth: 400, idealWidth: width, maxWidth: .infinity, minHeight: min(height, 300), idealHeight: height, maxHeight: .infinity).sharedLook()
        #endif
    }

    /// A page over the whole app. On a Mac it is a sheet, which needs `sheetRoom` for its size.
    func fullPage<Item: Identifiable, Page: View>(item: Binding<Item?>, @ViewBuilder page: @escaping (Item) -> Page) -> some View {
        #if os(iOS)
        return fullScreenCover(item: item, content: page)
        #else
        return sheet(item: item, content: page)
        #endif
    }

    /// Mac only: what swiping a row does, for a mouse.
    func rightClick<Items: View>(@ViewBuilder _ items: () -> Items) -> some View {
        #if os(iOS)
        return self
        #else
        return contextMenu(menuItems: items)
        #endif
    }
}
