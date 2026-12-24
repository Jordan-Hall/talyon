package com.golddesk.mobile.ui

import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.R
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.material3.Shapes
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The Android source of truth for docs/DESIGN.md; the same values are in
// design/tokens.json for iOS and the web. Change one, change all three.
//
// A trading screen is read at a glance, one-handed, often at night. The palette
// is one dark ink with a single warm accent reserved for "the thing you can act
// on"; saturation otherwise belongs only to direction and profit, which must
// never be misread. Numbers are the design, so every style uses tabular figures.
//
// Two layers. BASE tokens (surfaces, text, direction, status, type, spacing,
// touch size) are the same for every brand and cannot be overridden. The BRAND
// layer is the accent and its on-colours, read from the flavour's BuildConfig,
// so a new client is a flavour block and its assets, never a code change.
private val Ink = Color(0xFF0B0F14)
private val Panel = Color(0xFF121820)
private val Raised = Color(0xFF1A222C)
private val Line = Color(0xFF22303D)
private val Text = Color(0xFFE8ECF1)
private val Muted = Color(0xFF8A97A8)

private fun brandColour(argb: String, fallback: Long) = Color((argb.toLongOrNull(16) ?: fallback).toInt())

/**
 * The accent -- the one colour that means "you can act on this" -- and what is
 * written on it, for each theme. From the brand flavour, so a client build
 * recolours every button without touching a screen. Direction, profit and
 * status colours are deliberately NOT brandable: they mean the same thing
 * whoever the app belongs to.
 */
private val Gold = brandColour(BuildConfig.BRAND_ACCENT, 0xFFD9A441)
private val OnGold = brandColour(BuildConfig.BRAND_ON_ACCENT, 0xFF0B0F14)
private val GoldLight = brandColour(BuildConfig.BRAND_ACCENT_LIGHT, 0xFF8A6212)
private val OnGoldLight = brandColour(BuildConfig.BRAND_ON_ACCENT_LIGHT, 0xFFFFFFFF)

/**
 * Direction colour and theme, chosen once and read everywhere.
 *
 * Red against green is the one pair a red-green colour blind reader cannot
 * separate, and it is the pair trading software reaches for by default. The
 * accessible palette swaps it for blue against orange, which stays distinct
 * under deuteranopia and protanopia and also survives being printed or
 * screenshotted. Nothing anywhere should carry meaning in hue alone: every
 * zone is labelled, every direction is worded.
 */
object Palette {
    /** Blue/orange instead of green/red. Starts at the brand default until Prefs are read. */
    var colourBlind by mutableStateOf(BuildConfig.BRAND_COLOUR_BLIND_DEFAULT)

    /** "system" | "light" | "dark". */
    var themeMode by mutableStateOf("system")

    private val Green = Color(0xFF3FBF7F)
    private val Red = Color(0xFFEC635E)
    // Blue and orange: far apart in luminance as well as hue, so they separate
    // even when the hue difference is lost.
    private val Blue = Color(0xFF4C92F2)
    private val Orange = Color(0xFFF0902F)

    val up: Color get() = if (dark) { if (colourBlind) Blue else Green } else { if (colourBlind) Color(0xFF1D5FC1) else Color(0xFF087C59) }
    val down: Color get() = if (dark) { if (colourBlind) Orange else Red } else { if (colourBlind) Color(0xFFA84B00) else Color(0xFFB93838) }

    /**
     * Whether the app is currently dark, set once by [GoldDeskTheme].
     *
     * The chart paints on a Canvas, which is outside the composition and so
     * cannot read MaterialTheme. Its chrome used to be three hardcoded dark
     * constants, which is why the axis gutters stayed near-black on a light
     * chart — a strip of night down the side of a day.
     */
    var dark by mutableStateOf(true)

    /** The strip the price and time labels sit on. */
    val axisBackground: Color get() = if (dark) Color(0xFF0B0F14) else Color(0xFFFAFBFC)

    /** Axis labels: quieter than the candles, readable on either ground. */
    val axisText: Color get() = if (dark) Color(0xFFA8B2C1) else Color(0xFF55606F)

    /** Grid lines, which must be visible without competing with the price. */
    val grid: Color get() = if (dark) Color(0x2239424F) else Color(0x1F39424F)

    /** The brand accent for things the chart draws on its own (the month levels). */
    val accent: Color get() = if (dark) Gold else GoldLight
}

val ProfitGreen: Color get() = Palette.up
val LossRed: Color get() = Palette.down

/**
 * Label colour for text on a filled [background]: white or the dark background
 * ink, whichever contrasts more. White on the colour-blind loss orange is
 * 2.3 : 1; the dark ink on it is 8.4 : 1.
 */
fun readableOn(background: Color): Color {
    val ink = Color(0xFF0B0F14)
    fun contrast(a: Color, b: Color): Float {
        val (x, y) = a.luminance() to b.luminance()
        return (maxOf(x, y) + 0.05f) / (minOf(x, y) + 0.05f)
    }
    return if (contrast(Color.White, background) >= contrast(ink, background)) Color.White else ink
}

/**
 * "Look at this" -- a stale quote, a held channel, a missing stop. In the
 * colour-blind palette loss is orange, and amber beside orange is one colour
 * to a deuteranope, so warnings move to a light yellow there: far brighter
 * than the orange, and never shown without a triangle and a word anyway.
 */
val WarnAmber: Color get() = if (Palette.colourBlind) { if (Palette.dark) Color(0xFFF4DC5A) else Color(0xFF7A6400) } else { if (Palette.dark) Color(0xFFE0A106) else Color(0xFF8A5A00) }

/**
 * The desk's three states of health, the way a cockpit annunciator reads:
 * each has its own shape as well as its own colour (a dot, a triangle, an
 * octagon), so none of them depends on telling two hues apart.
 */
enum class Tone { OK, CAUTION, ALARM }

/** Foreground and ground for a status strip of this tone. */
internal fun Tone.colors(): Pair<Color, Color> = when (this) {
    Tone.OK -> (if (Palette.dark) Color(0xFFB9C4D2) else Color(0xFF3C4856)) to (if (Palette.dark) Color(0xFF121820) else Color(0xFFEFF2F6))
    Tone.CAUTION -> (if (Palette.dark) Color(0xFF1A1400) else Color(0xFF2B2100)) to WarnAmber
    // Alarm is the one filled, saturated strip in the app: white on a deep
    // red, or on a deep magenta in the colour-blind palette so it cannot be
    // mistaken for loss orange or warning yellow.
    Tone.ALARM -> Color.White to (if (Palette.colourBlind) Color(0xFF9C1F74) else Color(0xFFB3261E))
}

/** Corner radii, by what they round. tokens.json → base.radius. */
object Radius {
    val chip = 6.dp
    val control = 10.dp
    val panel = 12.dp
    val card = 14.dp
    val pill = 20.dp
    /** A Home section card: bigger than a card, smaller than the hero it sits under. */
    val section = 18.dp
    /** The Home hero, the largest surface that is not a sheet. */
    val hero = 24.dp
}

/**
 * Material's shape slots, from the radii above, so every stock component
 * (buttons, chips, menus, sheets, dialogs) rounds by the same hierarchy as
 * our own: the smaller the thing, the tighter its corner.
 */
internal val AppShapes = Shapes(
    extraSmall = RoundedCornerShape(Radius.chip),
    small = RoundedCornerShape(Radius.control),
    medium = RoundedCornerShape(Radius.panel),
    large = RoundedCornerShape(Radius.section),
    extraLarge = RoundedCornerShape(Radius.hero),
)

/**
 * The tonal elevation ladder (tokens.json → base.elevation). No shadows: a
 * raised thing is one step lighter than what it sits on, with a 1 dp outline.
 * [heroFrom]/[heroTo] are the only gradient in the app, on the Home hero, and
 * it runs between two ink tones -- never the accent, which stays reserved for
 * what you can act on.
 */
object Elevation {
    val surfaceHigh: Color get() = if (Palette.dark) Color(0xFF212B37) else Color(0xFFE9EDF2)
    val heroFrom: Color get() = if (Palette.dark) Color(0xFF16202B) else Color(0xFFFFFFFF)
    val heroTo: Color get() = if (Palette.dark) Color(0xFF0E141B) else Color(0xFFEEF2F6)
}

/**
 * Motion (tokens.json → base.motion). Motion explains a change of place,
 * never a change of number: prices, money and levels update in place.
 */
object Motion {
    const val QUICK = 120
    const val STANDARD = 200
    const val EMPHASIS = 320
    val standard = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    val enter = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    val exit = CubicBezierEasing(0.3f, 0f, 0.8f, 0.15f)
}

/** Spacing steps. Everything is laid out on these, never on odd numbers. */
object Space {
    val xs = 4.dp
    val s = 8.dp
    val m = 12.dp
    val l = 16.dp
    val xl = 24.dp
    val xxl = 32.dp
}

/**
 * The smallest thing a thumb is asked to hit: 48 real dp. The whole app is
 * drawn at [DENSITY_SCALE] (the owner's choice, for density), so 48.dp here
 * would be 37 real dp; this undoes the scale for touch targets only.
 */
val MinTap = (48f / DENSITY_SCALE).dp

/** Direction and sign in shapes and characters, so none of it rests on colour. */
object Glyph {
    const val UP = "▲"
    const val DOWN = "▼"
    const val MINUS = "−"
}

/** "+12.40" / "−3.10": a real minus sign, and a plus that is never left off. */
fun signed(value: Double, digits: Int = 2): String {
    if (!value.isFinite()) return "—"
    val body = String.format(java.util.Locale.UK, "%.${digits.coerceIn(0, 8)}f", kotlin.math.abs(value))
    val zero = body.all { it == '0' || it == '.' }
    return when { zero -> body; value > 0 -> "+$body"; else -> Glyph.MINUS + body }
}

private val dark = darkColorScheme(
    primary = Gold,
    onPrimary = OnGold,
    primaryContainer = Raised,
    onPrimaryContainer = Text,
    secondary = Muted,
    // What is picked: the brand's gold, quiet enough to sit under white words.
    secondaryContainer = Color(0xFF3A3120),
    onSecondaryContainer = Text,
    surfaceTint = Color.Transparent,
    background = Ink,
    onBackground = Text,
    surface = Panel,
    onSurface = Text,
    surfaceVariant = Raised,
    onSurfaceVariant = Muted,
    surfaceContainerLowest = Ink,
    surfaceContainerLow = Panel,
    surfaceContainer = Panel,
    surfaceContainerHigh = Raised,
    surfaceContainerHighest = Raised,
    error = Color(0xFFEC635E),
    outline = Line,
    outlineVariant = Line,
)

private val light = lightColorScheme(
    primary = GoldLight,
    onPrimary = OnGoldLight,
    background = Color(0xFFFAFBFC),
    surface = Color(0xFFFFFFFF),
    surfaceVariant = Color(0xFFF1F4F7),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFFFFFFF),
    surfaceContainer = Color(0xFFF7F9FB),
    surfaceContainerHighest = Color(0xFFE8EDF2),
    outlineVariant = Color(0xFFD5DAE1),
    surfaceContainerHigh = Color(0xFFF1F4F7),
    primaryContainer = Color(0xFFF4E8CD),
    onPrimaryContainer = Color(0xFF46310A),
    secondary = Color(0xFF647181),
    secondaryContainer = Color(0xFFE8EDF2),
    onSecondaryContainer = Color(0xFF263647),
    surfaceTint = Color.Transparent,
    onSurfaceVariant = Color(0xFF5C6673),
    onSurface = Color(0xFF10151B),
    onBackground = Color(0xFF10151B),
    error = Color(0xFFC0392F),
    outline = Color(0xFFD5DAE1),
)

private fun style(size: Int, weight: FontWeight, line: Int, letter: Float = 0f) = TextStyle(
    fontFamily = FontFamily.SansSerif, fontSize = size.sp, fontWeight = weight, lineHeight = line.sp,
    letterSpacing = letter.sp, fontFeatureSettings = "tnum",
)

/**
 * The display face: Fraunces (SIL OFL 1.1, bundled in res/font, licence in
 * assets/licenses). A soft, high-contrast serif for words that name a place --
 * screen titles, the Home hero, section cards -- so the app reads like a
 * well-set field guide rather than a terminal. Never used for a number: every
 * figure stays in the sans with tabular digits so columns line up.
 */
val DisplayFamily = FontFamily(
    Font(R.font.fraunces_medium, FontWeight.Medium),
    Font(R.font.fraunces_semibold, FontWeight.SemiBold),
)

private fun display(size: Int, weight: FontWeight, line: Int, letter: Float = 0f) = TextStyle(
    fontFamily = DisplayFamily, fontSize = size.sp, fontWeight = weight, lineHeight = line.sp, letterSpacing = letter.sp,
)

/** The display styles outside Material's slots (tokens.json → type.scale hero, section). */
object DisplayType {
    /** The Home hero line. Words only. */
    val hero: TextStyle = display(40, FontWeight.SemiBold, 46, -0.8f)
    /** Top bar titles and Home section card titles. */
    val section: TextStyle = display(20, FontWeight.SemiBold, 26, -0.2f)
}

/** headlineMedium's size in the sans, for the few places a headline is money. */
val Typography.headlineFigures: TextStyle get() = headlineMedium.copy(fontFamily = FontFamily.SansSerif, fontFeatureSettings = "tnum", letterSpacing = (-0.3f).sp)

// Elements-of-typographic-style scale: 34 / 24 / 18 / 15 / 13 / 11.
internal val AppTypography = Typography(
    displaySmall = style(34, FontWeight.SemiBold, 40, -0.5f),   // the price
    headlineMedium = display(24, FontWeight.SemiBold, 30, -0.3f), // screen title, in the display face
    headlineSmall = style(20, FontWeight.SemiBold, 26),
    titleLarge = style(18, FontWeight.SemiBold, 24),
    titleMedium = style(15, FontWeight.SemiBold, 22),           // row title
    titleSmall = style(13, FontWeight.SemiBold, 18),
    bodyLarge = style(15, FontWeight.Normal, 22),
    bodyMedium = style(13, FontWeight.Normal, 19),
    bodySmall = style(12, FontWeight.Normal, 17),
    labelLarge = style(13, FontWeight.Medium, 18),
    labelMedium = style(12, FontWeight.Medium, 16),
    labelSmall = style(11, FontWeight.Medium, 14),
)

@Composable
fun GoldDeskTheme(content: @Composable () -> Unit) {
    val useDark = when (Palette.themeMode) {
        "light" -> false
        "dark" -> true
        else -> isSystemInDarkTheme()
    }
    Palette.dark = useDark
    // Everything smaller, so more of the market fits on one screen. Scaling
    // density shrinks text and the dp spacing around it together, which keeps
    // the layout in proportion -- shrinking only the type leaves the padding
    // behind and the screen looks no denser.
    //
    // The owner asked for this explicitly and to ignore the usual accessibility
    // sizing, with one exception: fontScale is NOT taken from the system here,
    // so a phone-wide large-text setting no longer inflates the chart. Colour is
    // untouched -- the contrast and the colourblind-safe palette are the part of
    // accessibility that still has to hold.
    val base = LocalDensity.current
    CompositionLocalProvider(
        LocalDensity provides Density(base.density * DENSITY_SCALE, base.fontScale * FONT_SCALE),
    ) {
        MaterialTheme(
            colorScheme = if (useDark) dark else light,
            typography = AppTypography,
            shapes = AppShapes,
            content = content,
        )
    }
}

/** How much smaller everything is drawn. 1.0 is the phone's own density. */
internal const val DENSITY_SCALE = 0.78f

/** Text shrinks a little further than the boxes around it. */
private const val FONT_SCALE = 0.94f
