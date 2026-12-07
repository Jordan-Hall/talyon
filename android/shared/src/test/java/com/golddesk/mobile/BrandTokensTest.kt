package com.golddesk.mobile

import androidx.compose.ui.graphics.toArgb
import com.golddesk.mobile.ui.LossRed
import com.golddesk.mobile.ui.Palette
import com.golddesk.mobile.ui.ProfitGreen
import com.golddesk.mobile.ui.WarnAmber
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.contentOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.pow

/**
 * design/tokens.json is what iOS and the web read; Theme.kt and the flavour's
 * BuildConfig are what Android reads. These checks keep them the same and keep
 * every brand legible.
 */
class BrandTokensTest {
    private val tokens: JsonObject = Json.parseToJsonElement(
        listOf("../../design/tokens.json", "../design/tokens.json", "design/tokens.json").map(::File).first { it.isFile }.readText(),
    ).jsonObject

    private fun hex(s: String): Int = (0xFF000000 or s.removePrefix("#").toLong(16)).toInt()
    private fun JsonObject.str(k: String) = this[k]!!.jsonPrimitive.content
    private fun JsonObject.obj(k: String) = this[k]!!.jsonObject

    private fun luminance(argb: Int): Double {
        fun ch(v: Int): Double { val c = v / 255.0; return if (c <= 0.03928) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4) }
        return 0.2126 * ch(argb shr 16 and 0xFF) + 0.7152 * ch(argb shr 8 and 0xFF) + 0.0722 * ch(argb and 0xFF)
    }
    private fun contrast(a: Int, b: Int): Double {
        val (x, y) = luminance(a) to luminance(b)
        return (maxOf(x, y) + 0.05) / (minOf(x, y) + 0.05)
    }

    @Test
    fun everyBrandPassesTheContrastChecks() {
        val base = tokens.obj("base")
        val limits = base.obj("contrast")
        val darkBg = hex(base.obj("color").obj("dark").str("background"))
        val lightBg = hex(base.obj("color").obj("light").str("background"))
        for (b in tokens["brands"]!!.jsonArray.map { it.jsonObject }) {
            val a = b.obj("accent")
            val id = b.str("id")
            fun check(name: String, ratio: Double) {
                val need = limits[name]!!.jsonPrimitive.content.toDouble()
                assertTrue("$id $name is ${"%.2f".format(ratio)}, needs $need", ratio >= need)
            }
            check("accentOnDarkBackground", contrast(hex(a.str("dark")), darkBg))
            check("onAccentOnAccent", contrast(hex(a.str("onDark")), hex(a.str("dark"))))
            check("accentLightOnLightBackground", contrast(hex(a.str("light")), lightBg))
            check("onAccentLightOnAccentLight", contrast(hex(a.str("onLight")), hex(a.str("light"))))
        }
    }

    /** CIE L*a*b* of an sRGB colour (D65), for ΔE76 distances. */
    private fun lab(argb: Int): DoubleArray {
        fun lin(v: Int): Double { val c = v / 255.0; return if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4) }
        val (r, g, b) = Triple(lin(argb shr 16 and 0xFF), lin(argb shr 8 and 0xFF), lin(argb and 0xFF))
        val x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
        val y = 0.2126 * r + 0.7152 * g + 0.0722 * b
        val z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883
        fun f(t: Double) = if (t > 0.008856) Math.cbrt(t) else 7.787 * t + 16.0 / 116
        return doubleArrayOf(116 * f(y) - 16, 500 * (f(x) - f(y)), 200 * (f(y) - f(z)))
    }
    private fun deltaE(a: Int, b: Int): Double { val (p, q) = lab(a) to lab(b); return Math.sqrt((0..2).sumOf { (p[it] - q[it]).pow(2) }) }

    @Test
    fun noBrandAccentCanBeMistakenForProfitLossOrWarning() {
        // docs/DESIGN.md: the accent keeps ΔE76 >= 15 from the standard dark
        // profit, loss and caution colours. (Under deuteranopia a gold accent
        // cannot clear loss orange; the doc says how the design copes.)
        val c = tokens.obj("base").obj("color")
        val std = c.obj("direction").obj("standard").obj("dark")
        val others = listOf(std.str("up"), std.str("down"), c.obj("status").obj("caution").obj("standard").obj("dark").str("bg")).map(::hex)
        for (b in tokens["brands"]!!.jsonArray.map { it.jsonObject }) {
            val accent = hex(b.obj("accent").str("dark"))
            for (o in others) assertTrue("${b.str("id")} accent is ΔE ${"%.1f".format(deltaE(accent, o))} from ${Integer.toHexString(o)}", deltaE(accent, o) >= 15.0)
        }
    }

    @Test
    fun spacingRadiiAndTypeMatchTheTokens() {
        val base = tokens.obj("base")
        fun n(o: JsonObject, k: String) = o[k]!!.jsonPrimitive.content.toFloat()
        val space = base.obj("space")
        assertEquals(listOf("xs", "s", "m", "l", "xl").map { n(space, it) },
            listOf(com.golddesk.mobile.ui.Space.xs, com.golddesk.mobile.ui.Space.s, com.golddesk.mobile.ui.Space.m, com.golddesk.mobile.ui.Space.l, com.golddesk.mobile.ui.Space.xl).map { it.value })
        val radius = base.obj("radius")
        val r = com.golddesk.mobile.ui.Radius
        assertEquals(listOf("chip", "control", "panel", "card", "pill").map { n(radius, it) }, listOf(r.chip, r.control, r.panel, r.card, r.pill).map { it.value })
        val scale = base.obj("type").obj("scale")
        val t = com.golddesk.mobile.ui.AppTypography
        val styles = mapOf("display" to t.displaySmall, "headline" to t.headlineMedium, "headlineS" to t.headlineSmall, "titleL" to t.titleLarge,
            "titleM" to t.titleMedium, "titleS" to t.titleSmall, "bodyL" to t.bodyLarge, "bodyM" to t.bodyMedium, "bodyS" to t.bodySmall,
            "labelL" to t.labelLarge, "labelM" to t.labelMedium, "labelS" to t.labelSmall)
        for ((k, s) in styles) {
            val tok = scale.obj(k)
            assertEquals("$k size", n(tok, "size"), s.fontSize.value)
            assertEquals("$k line", n(tok, "line"), s.lineHeight.value)
            assertEquals("$k weight", n(tok, "weight").toInt(), s.fontWeight!!.weight)
        }
        assertEquals(n(base.obj("touch"), "minTarget"), com.golddesk.mobile.ui.MinTap.value * n(base.obj("touch"), "androidDensityScale"), 0.01f)
    }

    private fun allBrands(): List<JsonObject> {
        val list = tokens["brands"]!!.jsonArray.map { it.jsonObject }.toMutableList()
        val pack = listOf("../../brands-private/brands.json", "../brands-private/brands.json", "brands-private/brands.json")
            .map(::File).firstOrNull { it.isFile }
        if (pack != null) {
            val parsed = Json.parseToJsonElement(pack.readText())
            val extra = when (parsed) {
                is kotlinx.serialization.json.JsonArray -> parsed.map { it.jsonObject }
                is JsonObject -> parsed["brands"]?.jsonArray?.map { it.jsonObject } ?: listOf(parsed)
                else -> emptyList()
            }
            for (ob in extra) {
                val idx = list.indexOfFirst { it.str("id") == ob.str("id") }
                if (idx >= 0) list[idx] = ob else list.add(ob)
            }
        }
        return list
    }

    @Test
    fun thisFlavoursBrandThemeIsTheOneInTheTokens() {
        val brand = allBrands().first { it.str("id") == BuildConfig.FLAVOR }
        val a = brand.obj("accent")
        assertEquals(brand.str("name"), BuildConfig.BRAND_NAME)
        assertEquals(brand.str("id"), BuildConfig.BRAND_ID)
        assertEquals(brand["hubTenant"]?.jsonPrimitive?.contentOrNull ?: brand.str("id"), BuildConfig.HUB_TENANT)
        fun same(json: String, build: String) = assertEquals(json.removePrefix("#").uppercase(), build.uppercase().takeLast(6))
        same(a.str("dark"), BuildConfig.BRAND_ACCENT)
        same(a.str("onDark"), BuildConfig.BRAND_ON_ACCENT)
        same(a.str("light"), BuildConfig.BRAND_ACCENT_LIGHT)
        same(a.str("onLight"), BuildConfig.BRAND_ON_ACCENT_LIGHT)
        val android = brand.obj("android")
        assertEquals(brand.obj("defaults")["colourBlind"]!!.jsonPrimitive.content.toBoolean(), BuildConfig.BRAND_COLOUR_BLIND_DEFAULT)
        assertEquals(brand["customerApp"]!!.jsonPrimitive.content.toBoolean(), BuildConfig.BRAND_CUSTOMER_APP)
        assertEquals(android["terminalBridge"]!!.jsonPrimitive.content.toBoolean(), BuildConfig.SUPPORTS_TERMINAL_BRIDGE)
        assertEquals(android["symbols"]!!.jsonArray.joinToString(",") { it.jsonPrimitive.content }, BuildConfig.BRAND_SYMBOLS)
        val expectedAppId = android["applicationId"]?.jsonPrimitive?.contentOrNull
            ?: ("com.golddesk.mobile" + android["applicationIdSuffix"]?.jsonPrimitive?.contentOrNull.orEmpty())
        assertEquals(expectedAppId, BuildConfig.NATIVE_APPLICATION_ID)
        // The brand's own feed, else its feed on the hub the build carries, else none.
        val own = android["updateFeedUrl"]?.jsonPrimitive?.contentOrNull
        val onHub = BuildConfig.HUB_URL.takeIf { it.isNotBlank() }?.let { "${it.trimEnd('/')}/v1/app/${BuildConfig.HUB_TENANT}/latest.json" }
        assertEquals(own ?: onHub.orEmpty(), BuildConfig.UPDATE_FEED_URL)
    }

    /**
     * The same check the build makes (android/brands.gradle.kts refuses a
     * brand like this before compiling), kept here so the rule has a test.
     */
    @Test
    fun everyBrandHasEveryRequiredFieldAndAsset() {
        val schema = tokens.obj("brandSchema")
        fun JsonObject.at(path: String): kotlinx.serialization.json.JsonElement? =
            path.split('.').fold(this as kotlinx.serialization.json.JsonElement?) { node, key -> (node as? JsonObject)?.get(key) }
                ?.takeUnless { it is kotlinx.serialization.json.JsonNull }
        val res = listOf("src", "shared/src", "android/shared/src").map(::File).first { File(it, "main").isDirectory }
        val missing = tokens["brands"]!!.jsonArray.map { it.jsonObject }.flatMap { b ->
            val id = b.str("id")
            schema["required"]!!.jsonArray.map { it.jsonPrimitive.content }.filter { b.at(it) == null }.map { "$id: $it" } +
                schema["assets"]!!.jsonArray.map { it.jsonPrimitive.content }.filterNot { File(res, "$id/res/$it").isFile || (it == "drawable/ic_launcher_foreground.xml" && File(res, "$id/res/drawable-xxxhdpi/ic_launcher_foreground.png").isFile) }.map { "$id: src/$id/res/$it" }
        }
        assertEquals(emptyList<String>(), missing)
        val defaults = tokens["brands"]!!.jsonArray.count { it.jsonObject.at("android.default")?.jsonPrimitive?.content == "true" }
        assertEquals("exactly one default brand (the owner's app)", 1, defaults)
    }

    /** A destructive confirm is filled in the loss colour; its words must stay legible in every palette. */
    @Test
    fun theLabelOnALossFillIsLegibleInEveryPalette() {
        for (cb in listOf(false, true)) for (dark in listOf(true, false)) {
            Palette.colourBlind = cb; Palette.dark = dark
            val fill = LossRed.toArgb()
            val label = com.golddesk.mobile.ui.readableOn(LossRed).toArgb()
            val ratio = contrast(label, fill)
            assertTrue("cb=$cb dark=$dark label on loss is ${"%.2f".format(ratio)}", ratio >= 4.5)
        }
        Palette.colourBlind = false; Palette.dark = true
    }

    @Test
    fun directionAndWarningColoursMatchTheTokens() {
        val c = tokens.obj("base").obj("color")
        val dir = c.obj("direction")
        val caution = c.obj("status").obj("caution")
        for (cb in listOf(false, true)) for (dark in listOf(true, false)) {
            Palette.colourBlind = cb; Palette.dark = dark
            val set = dir.obj(if (cb) "colourBlind" else "standard").obj(if (dark) "dark" else "light")
            assertEquals("up cb=$cb dark=$dark", hex(set.str("up")), ProfitGreen.toArgb())
            assertEquals("down cb=$cb dark=$dark", hex(set.str("down")), LossRed.toArgb())
            val warn = caution.obj(if (cb) "colourBlind" else "standard").obj(if (dark) "dark" else "light")
            assertEquals("caution cb=$cb dark=$dark", hex(warn.str("bg")), WarnAmber.toArgb())
        }
        Palette.colourBlind = false; Palette.dark = true
    }
}
