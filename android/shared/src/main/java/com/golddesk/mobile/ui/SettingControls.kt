package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.util.Locale

/*
 * The two controls every setting is made of: a switch with one sentence, and
 * a stepper with one sentence. Kept plain so each setting reads the same.
 */

/**
 * True where a control's explanation sits behind a small "Why?" link instead
 * of printed under it. The Strategies and Settings screens turn it on at their
 * root; everywhere else the sentence still prints under the control.
 */
internal val LocalWhyLinks = staticCompositionLocalOf { false }

/**
 * A small "Why?" text button that opens [words] in a dialog. The words are
 * the same ones that used to print under the control; only where they show
 * changed. [title] heads the dialog, usually the control's own name.
 */
@Composable
internal fun WhyLink(words: String, title: String? = null, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    TextButton(
        onClick = { open = true },
        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
        modifier = modifier.heightIn(min = 32.dp).testTag("why"),
    ) { Text("Why?", style = MaterialTheme.typography.labelMedium) }
    if (open) AlertDialog(
        onDismissRequest = { open = false },
        confirmButton = { TextButton(onClick = { open = false }, modifier = Modifier.testTag("why-close")) { Text("Got it") } },
        title = title?.let { { Text(it) } },
        text = { Text(words, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState())) },
    )
}

/** An explanation: a "Why?" link where [LocalWhyLinks] is on, else the plain muted line. */
@Composable
internal fun Explain(words: String, title: String? = null, modifier: Modifier = Modifier) {
    if (LocalWhyLinks.current) WhyLink(words, title, modifier) else Hint(words, modifier)
}

/** A title and its "Why?" link on one line, so the link sits beside what it explains. */
@Composable
private fun TitleWithWhy(title: String, sentence: String?, enabled: Boolean, large: Boolean) {
    val colour = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant
    val style = if (large) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.bodyMedium
    if (sentence != null && LocalWhyLinks.current) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = style, color = colour, modifier = Modifier.weight(1f, fill = false))
            WhyLink(sentence, title)
        }
    } else {
        Text(title, style = style, color = colour)
        sentence?.let { Hint(it) }
    }
}

/** A title, one sentence of what it does, and its switch. */
@Composable
internal fun SwitchLine(title: String, sentence: String, checked: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().settingSpot(title).padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 8.dp)) {
            TitleWithWhy(title, sentence, enabled, large = true)
        }
        Switch(checked = checked, enabled = enabled, onCheckedChange = onChange)
    }
}

/**
 * A number changed with − and +, kept between [min] and [max], each tap one [step].
 * [sentence] is optional so a stepper under a switch can share that switch's sentence.
 */
@Composable
internal fun StepperLine(
    title: String,
    value: Double,
    step: Double,
    min: Double,
    max: Double,
    sentence: String? = null,
    unit: String = "",
    enabled: Boolean = true,
    onChange: (Double) -> Unit,
) {
    fun snap(v: Double) = (Math.round(v / step) * step).coerceIn(min, max)
    Row(Modifier.fillMaxWidth().settingSpot(title).padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Column(Modifier.weight(1f)) {
            TitleWithWhy(title, sentence, enabled, large = false)
        }
        OutlinedButton(onClick = { onChange(snap(value - step)) }, enabled = enabled && value > min, modifier = Modifier.heightIn(min = MinTap)) { Text("−") }
        Text(plainNumber(value) + unit, style = MaterialTheme.typography.titleSmall, textAlign = TextAlign.Center, modifier = Modifier.widthIn(min = 56.dp))
        OutlinedButton(onClick = { onChange(snap(value + step)) }, enabled = enabled && value < max, modifier = Modifier.heightIn(min = MinTap)) { Text("+") }
    }
}

/**
 * The advanced controls of a settings group, hidden behind "More options" at
 * the end of the group (docs/UX_GUIDE.md, layout rule 7). Hiding them never
 * changes a value. [changed] counts hidden values that differ from their
 * defaults, so a collapsed group still says when something in it is not
 * standard.
 */
@Composable
internal fun MoreOptions(changed: Int = 0, name: String = "More options", content: @Composable () -> Unit) {
    var open by remember { mutableStateOf(false) }
    OpenForSetting(name, open) { open = true }
    if (open) content()
    else if (changed > 0) Hint(if (changed == 1) "1 more option changed from the default." else "$changed more options changed from the default.")
    TextButton(onClick = { open = !open }, modifier = Modifier.heightIn(min = MinTap)) { Text(if (open) "Fewer options" else "More options") }
}

/** 2 not 2.0, 0.25 not 0.25000001. */
internal fun plainNumber(v: Double): String {
    val rounded = Math.round(v * 100) / 100.0
    return if (rounded == Math.floor(rounded) && Math.abs(rounded) < 1e9) rounded.toLong().toString()
        else String.format(Locale.UK, "%.2f", rounded).trimEnd('0').trimEnd('.')
}
