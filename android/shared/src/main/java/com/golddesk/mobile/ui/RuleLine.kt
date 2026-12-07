package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** Pure helpers for building concise one-line rule summaries from plain strings. */
object RuleLineFormatter {
    fun compactSummary(lines: List<String>, fallback: String = "Default trading rules"): String {
        val clean = lines.map { it.trim() }.filter { it.isNotEmpty() }
        return if (clean.isEmpty()) fallback else clean.joinToString(" · ")
    }
}

/** A titled group of plain lines under the main ones in the sheet, bulleted or as paragraphs. */
data class RuleSection(val title: String, val lines: List<String>, val bulleted: Boolean = true)

/**
 * Reusable one-line rule summary row (DESIGN.md: "Simple on top, full control one level down").
 *
 * Takes only plain strings so any card (signal, trader, strategy, position) can show
 * active trading rules on one calm line and open a bottom sheet on tap to inspect or edit.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RuleLine(
    summary: String,
    modifier: Modifier = Modifier,
    label: String = "Rules",
    detailTitle: String = "Trading rules",
    detailLines: List<String> = emptyList(),
    sourceNote: String = "",
    /** Extra groups shown after [detailLines], each under its own small title. */
    sections: List<RuleSection> = emptyList(),
    editLabel: String = "Edit rules",
    onEdit: (() -> Unit)? = null,
) {
    var open by remember { mutableStateOf(false) }
    val shownSections = sections.map { it.copy(lines = it.lines.map { l -> l.trim() }.filter { l -> l.isNotEmpty() }) }.filter { it.lines.isNotEmpty() }
    val interactive = detailLines.isNotEmpty() || sourceNote.isNotBlank() || shownSections.isNotEmpty() || onEdit != null

    Surface(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(Radius.control))
            .then(if (interactive) Modifier.clickable { open = true } else Modifier),
        color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.65f),
        shape = RoundedCornerShape(Radius.control),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (label.isNotBlank()) {
                Text(
                    label,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.width(8.dp))
            }
            Text(
                summary.ifBlank { "Default trading rules" },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (interactive) {
                Spacer(Modifier.width(8.dp))
                Text(
                    "›",
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }

    if (open) {
        ModalBottomSheet(
            onDismissRequest = { open = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = MaterialTheme.colorScheme.surface,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(detailTitle, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    if (sourceNote.isNotBlank()) {
                        Text(sourceNote, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }

                HorizontalDivider()

                val shownLines = detailLines.map { it.trim() }.filter { it.isNotEmpty() }.ifEmpty { listOf(summary) }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    shownLines.forEach { line ->
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                            Text("•", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.width(8.dp))
                            Text(line, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                        }
                    }
                }

                shownSections.forEach { section ->
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(section.title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)
                        section.lines.forEach { line ->
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                                if (section.bulleted) {
                                    Text("•", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
                                    Spacer(Modifier.width(8.dp))
                                }
                                Text(line, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }

                Spacer(Modifier.height(4.dp))

                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedButton(
                        onClick = { open = false },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                        shape = RoundedCornerShape(Radius.control),
                    ) {
                        Text("Close")
                    }
                    if (onEdit != null) {
                        Button(
                            onClick = { open = false; onEdit() },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                            shape = RoundedCornerShape(Radius.control),
                        ) {
                            Text(editLabel)
                        }
                    }
                }
                Spacer(Modifier.height(16.dp))
            }
        }
    }
}
