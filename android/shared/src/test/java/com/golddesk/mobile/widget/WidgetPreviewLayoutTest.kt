package com.golddesk.mobile.widget

import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import org.w3c.dom.Node
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/**
 * A widget picker preview is inflated as RemoteViews, which refuses any view it does not
 * know: a plain <View> made the launcher say "Couldn't add widget". Resource processing
 * does not catch that, so this test reads every preview and every widget provider.
 */
class WidgetPreviewLayoutTest {
    private val allowed = setOf(
        "FrameLayout", "LinearLayout", "RelativeLayout", "GridLayout",
        "TextView", "ImageView", "ProgressBar", "Button", "ImageButton",
    )

    private fun res(): File = listOf(File("src/main/res"), File("shared/src/main/res")).first { it.isDirectory }

    private fun parse(f: File): Element =
        DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(f).documentElement

    private fun tags(e: Element): List<String> {
        val out = mutableListOf(e.tagName)
        val kids = e.childNodes
        for (i in 0 until kids.length) {
            val n = kids.item(i)
            if (n.nodeType == Node.ELEMENT_NODE) out += tags(n as Element)
        }
        return out
    }

    private fun previews(): List<File> =
        File(res(), "layout").listFiles { f -> f.name.startsWith("widget_preview_") && f.name.endsWith(".xml") }.orEmpty().toList()

    @Test
    fun everyPreviewUsesOnlyViewsRemoteViewsAccepts() {
        val files = previews()
        assertTrue("no widget previews found", files.size >= 7)
        files.forEach { f ->
            val bad = tags(parse(f)).filterNot { it in allowed }
            assertTrue("${f.name} uses ${bad.distinct()}, which a widget preview cannot show", bad.isEmpty())
        }
    }

    @Test
    fun everyProviderNamesAPreviewThatExists() {
        val providers = File(res(), "xml").listFiles { f -> f.name.startsWith("widget_") && f.name.endsWith(".xml") }.orEmpty()
        assertTrue(providers.size >= 7)
        val names = previews().map { it.name.removeSuffix(".xml") }.toSet()
        providers.forEach { f ->
            val layout = parse(f).getAttributeNS("http://schemas.android.com/apk/res/android", "previewLayout")
            assertTrue("${f.name} has no previewLayout", layout.startsWith("@layout/"))
            assertTrue("${f.name} names $layout, which does not exist", layout.removePrefix("@layout/") in names)
        }
    }
}
