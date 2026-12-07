import DeskKit
import SwiftUI
import UIKit

// docs/DESIGN.md on iOS. Every value comes from design/tokens.json through the
// generated Tokens.swift; nothing here is a colour or size literal of its own.
//
// Two layers. The base (surfaces, text, direction, status, type, spacing,
// touch size) is the same for every brand. The brand layer is the accent and
// its on-colours, picked by the target's GDBrandId, so a new client is
// configuration and assets, never a code change.

extension UIColor {
    /// A colour from 0xRRGGBB.
    convenience init(rgb: RGBHex) {
        self.init(red: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255,
                  blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }
}

enum Theme {
    /// This build's brand, from its Info.plist. It never changes while the app runs.
    static let brand = Brand(info: Bundle.main.infoDictionary ?? [:])

    /// Blue/orange instead of green/red, light yellow caution and magenta
    /// alarm, for red-green colour blindness. Set on the Engine page and read
    /// whenever a colour is drawn; nothing carries meaning in hue alone either way.
    static let colourBlindKey = "colourBlind"
    static var colourBlind: Bool { UserDefaults.standard.bool(forKey: colourBlindKey) }

    /// A colour that follows the light or dark theme.
    static func dynamic(dark: RGBHex, light: RGBHex) -> Color {
        Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(rgb: dark) : UIColor(rgb: light) })
    }

    /// A colour that follows the theme and the colour-blind setting.
    private static func palette(_ pick: @escaping (_ dark: Bool, _ colourBlind: Bool) -> RGBHex) -> Color {
        Color(uiColor: UIColor { UIColor(rgb: pick($0.userInterfaceStyle == .dark, Theme.colourBlind)) })
    }

    // MARK: ground and text

    static let background = dynamic(dark: Tokens.dark.background, light: Tokens.light.background)
    static let surface = dynamic(dark: Tokens.dark.surface, light: Tokens.light.surface)
    static let surfaceRaised = dynamic(dark: Tokens.dark.surfaceRaised, light: Tokens.light.surfaceRaised)
    static let outline = dynamic(dark: Tokens.dark.outline, light: Tokens.light.outline)
    static let text = dynamic(dark: Tokens.dark.text, light: Tokens.light.text)
    static let textMuted = dynamic(dark: Tokens.dark.textMuted, light: Tokens.light.textMuted)

    // MARK: brand

    /// The one colour that means "you can act on this".
    static let accent = dynamic(dark: brand.theme.accentDark, light: brand.theme.accentLight)
    /// Text and icons on a filled accent.
    static let onAccent = dynamic(dark: brand.theme.onAccentDark, light: brand.theme.onAccentLight)

    // MARK: direction, profit and loss

    /// Buy, profit, long.
    static let up = Theme.palette { dark, cb in
        (cb ? (dark ? Tokens.Direction.colourBlindDark : Tokens.Direction.colourBlindLight)
            : (dark ? Tokens.Direction.standardDark : Tokens.Direction.standardLight)).up
    }

    /// Sell, loss, short; also the destructive action colour.
    static let down = Theme.palette { dark, cb in
        (cb ? (dark ? Tokens.Direction.colourBlindDark : Tokens.Direction.colourBlindLight)
            : (dark ? Tokens.Direction.standardDark : Tokens.Direction.standardLight)).down
    }

    static func tone(_ t: Tone) -> Color {
        switch t {
        case .gain: return up
        case .loss: return down
        case .neutral: return text
        }
    }

    // MARK: desk health

    /// Caution as a colour for text and borders ("price not live", a missing
    /// stop). Never alone: always with a triangle or words.
    static let caution = Theme.palette { dark, cb in Theme.status(.caution, dark: dark, colourBlind: cb).bg }

    static func status(_ tone: StatusTone, dark: Bool, colourBlind: Bool) -> StatusColours {
        switch tone {
        case .ok:
            return dark ? Tokens.Status.okDark : Tokens.Status.okLight
        case .caution:
            if colourBlind { return dark ? Tokens.Status.cautionColourBlindDark : Tokens.Status.cautionColourBlindLight }
            return dark ? Tokens.Status.cautionStandardDark : Tokens.Status.cautionStandardLight
        case .alarm:
            return colourBlind ? Tokens.Status.alarmColourBlind : Tokens.Status.alarmStandard
        }
    }

    /// A status strip's text colour for this tone.
    static func statusForeground(_ tone: StatusTone) -> Color {
        Theme.palette { dark, cb in Theme.status(tone, dark: dark, colourBlind: cb).fg }
    }

    /// A status strip's fill for this tone.
    static func statusBackground(_ tone: StatusTone) -> Color {
        Theme.palette { dark, cb in Theme.status(tone, dark: dark, colourBlind: cb).bg }
    }

    // MARK: space, shape, touch

    enum Space {
        static let xs = CGFloat(Tokens.Space.xs)
        static let s = CGFloat(Tokens.Space.s)
        static let m = CGFloat(Tokens.Space.m)
        static let l = CGFloat(Tokens.Space.l)
        static let xl = CGFloat(Tokens.Space.xl)
    }

    enum Radius {
        static let chip = CGFloat(Tokens.Radius.chip)
        static let control = CGFloat(Tokens.Radius.control)
        static let panel = CGFloat(Tokens.Radius.panel)
        static let card = CGFloat(Tokens.Radius.card)
        static let pill = CGFloat(Tokens.Radius.pill)
    }

    /// The smallest thing a thumb is asked to hit, in points (docs/DESIGN.md: 44 pt on iOS).
    static let minTap: CGFloat = 44
}

// MARK: - type

/// The token type scale. Each role scales with Dynamic Type from its token
/// size and always uses tabular figures, so columns of prices line up.
enum TextRole {
    case display, headline, headlineS, titleL, titleM, titleS, bodyL, bodyM, bodyS, labelL, labelM, labelS

    var token: TypeToken {
        switch self {
        case .display: return Tokens.TypeScale.display
        case .headline: return Tokens.TypeScale.headline
        case .headlineS: return Tokens.TypeScale.headlineS
        case .titleL: return Tokens.TypeScale.titleL
        case .titleM: return Tokens.TypeScale.titleM
        case .titleS: return Tokens.TypeScale.titleS
        case .bodyL: return Tokens.TypeScale.bodyL
        case .bodyM: return Tokens.TypeScale.bodyM
        case .bodyS: return Tokens.TypeScale.bodyS
        case .labelL: return Tokens.TypeScale.labelL
        case .labelM: return Tokens.TypeScale.labelM
        case .labelS: return Tokens.TypeScale.labelS
        }
    }

    /// The system style whose Dynamic Type curve this role follows.
    var scalesLike: Font.TextStyle {
        switch self {
        case .display: return .largeTitle
        case .headline: return .title
        case .headlineS: return .title3
        case .titleL: return .headline
        case .titleM, .bodyL: return .body
        case .titleS, .bodyM, .labelL: return .subheadline
        case .bodyS, .labelM: return .footnote
        case .labelS: return .caption
        }
    }

    var weight: Font.Weight {
        switch token.weight {
        case ..<450: return .regular
        case ..<550: return .medium
        case ..<650: return .semibold
        default: return .bold
        }
    }
}

private struct TextRoleModifier: ViewModifier {
    let role: TextRole
    @ScaledMetric private var size: CGFloat

    init(_ role: TextRole) {
        self.role = role
        _size = ScaledMetric(wrappedValue: CGFloat(role.token.size), relativeTo: role.scalesLike)
    }

    func body(content: Content) -> some View {
        content
            .font(.system(size: size, weight: role.weight))
            .tracking(CGFloat(role.token.tracking))
            .monospacedDigit()
    }
}

extension View {
    /// Sets text in one of the design's type roles.
    func textRole(_ role: TextRole) -> some View { modifier(TextRoleModifier(role)) }

    /// Tabular figures, so columns of prices line up.
    func figures() -> some View { monospacedDigit() }
}

// MARK: - small shared pieces

/// A label over a value.
struct Metric: View {
    var label: String
    var value: String
    var tone: Tone = .neutral

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).textRole(.labelM).foregroundStyle(Theme.textMuted)
            Text(value).textRole(.titleM).foregroundStyle(Theme.tone(tone))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A key and its value on one line.
struct KeyValueRow: View {
    var key: String
    var value: String
    var valueColor: Color = Theme.text

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(key).foregroundStyle(Theme.textMuted)
            Spacer()
            Text(value).foregroundStyle(valueColor).multilineTextAlignment(.trailing)
        }
        .textRole(.bodyL)
    }
}

/// "▲ Buy" / "▼ Sell limit" as a tag: direction by shape and word, then colour.
struct DirectionTag: View {
    var wire: String

    var body: some View {
        let c = Format.isBuy(wire) ? Theme.up : Theme.down
        Text(Format.directionTag(wire))
            .textRole(.titleS)
            .lineLimit(1)
            .foregroundStyle(c)
            .padding(.horizontal, Theme.Space.s)
            .padding(.vertical, 3)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(c.opacity(0.14)))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.chip).stroke(c.opacity(0.6)))
    }
}

/// Money with its sign, an arrow and its colour: three cues for one fact.
struct MoneyText: View {
    var value: Double
    var currency: String
    var role: TextRole = .headlineS

    var body: some View {
        Text(Format.money(value, currency: currency))
            .textRole(role)
            .lineLimit(1)
            .minimumScaleFactor(0.7)
            .foregroundStyle(Theme.tone(Tone(value)))
    }
}

/// Shown where a page has nothing yet: what will appear, and how it gets there.
struct EmptyCard: View {
    var title: String
    var message: String

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(title).textRole(.titleM)
            Text(message).textRole(.bodyM).foregroundStyle(Theme.textMuted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Theme.Space.l)
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}

/// A mutually exclusive choice of up to four options: a full-width switch
/// whose selected option is ticked as well as filled (docs/DESIGN.md, Choices).
struct ChoiceBar<Value: Hashable>: View {
    var options: [(value: Value, label: String)]
    @Binding var selection: Value
    var enabled = true

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.offset) { index, option in
                let selected = option.value == selection
                Button {
                    selection = option.value
                } label: {
                    Text(selected ? "\u{2713} \(option.label)" : option.label)
                        .textRole(.labelL)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                        .frame(maxWidth: .infinity, minHeight: Theme.minTap)
                        .foregroundStyle(selected ? Theme.onAccent : Theme.text)
                        .background(selected ? Theme.accent : Color.clear)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
                if index < options.count - 1 {
                    Rectangle().fill(Theme.outline).frame(width: 1)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.control))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control).stroke(Theme.outline))
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
    }
}
