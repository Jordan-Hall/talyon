package com.golddesk.mobile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.MyMarkets

/**
 * Add a market to the chart's drop-down: search every symbol the MT5 account
 * offers, by broker name or by what it reads as, and tap one to add it and
 * open it on the chart.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AddMarketSheet(
    all: Collection<String>,
    shown: List<String>,
    labelOf: (String) -> String,
    onAdd: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var query by remember { mutableStateOf("") }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Add a market", style = MaterialTheme.typography.titleLarge)
            OutlinedTextField(query, { query = it }, label = { Text("Search, e.g. EURUSD or oil") }, singleLine = true,
                modifier = Modifier.fillMaxWidth().testTag("market-search"))
            if (all.isEmpty()) Hint("Your broker's markets show here once your MT5 account is connected.")
            else {
                val found = MyMarkets.search(all, shown, query, labelOf)
                if (found.isEmpty()) Hint(if (query.isBlank()) "Every market your broker offers is already on your list." else "No market called \"${query.trim()}\" at your broker.")
                for (sym in found) {
                    val label = labelOf(sym)
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = MinTap).clickable { onAdd(sym) }
                            .semantics { contentDescription = "Add $label" }.testTag("add-market-$sym"),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(label, style = MaterialTheme.typography.titleSmall)
                            if (label != sym) Text(sym, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        Text("Add", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    }
                }
            }
            Hint("Prices for a market start when you open it on the chart. Adding one never makes a strategy trade it.")
        }
    }
}

/**
 * The member's markets, as on the drop-down. Swipe a market, or tap its bin,
 * to remove it; like deleting a strategy it asks first, and a market with an
 * open trade, a pending order or a strategy that is on says why it stays.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EditMarketsSheet(
    list: List<String>,
    labelOf: (String) -> String,
    /** Why this market cannot be removed yet, or null when it can. */
    whyKeep: (String) -> String?,
    onRemove: (String) -> Unit,
    onAdd: () -> Unit,
    onDismiss: () -> Unit,
) {
    var asking by remember { mutableStateOf<String?>(null) }
    var refused by remember { mutableStateOf<String?>(null) }
    val ask: (String) -> Unit = { sym -> val why = whyKeep(sym); if (why != null) refused = why else { refused = null; asking = sym } }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Your markets", style = MaterialTheme.typography.titleLarge)
            refused?.let { why ->
                Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth().testTag("market-refused")) {
                    Text(why, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.padding(12.dp))
                }
            }
            for (sym in list) {
                val label = labelOf(sym)
                SwipeAction("Remove", onAction = { ask(sym) }) {
                    Surface(color = MaterialTheme.colorScheme.background) {
                        Row(Modifier.fillMaxWidth().heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(label, style = MaterialTheme.typography.titleSmall)
                                if (label != sym) Text(sym, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            IconButton(onClick = { ask(sym) }, modifier = Modifier.testTag("remove-market-$sym")) { Icon(Icons.Outlined.Delete, "Remove $label") }
                        }
                    }
                }
            }
            TextButton(onClick = onAdd, modifier = Modifier.heightIn(min = MinTap)) { Text("+ Add a market") }
            Hint("Swipe a market or tap its bin to remove it from the drop-down. Add it back any time.")
        }
    }
    asking?.let { sym ->
        DestructiveConfirmSheet(
            title = "Remove ${labelOf(sym)}?",
            body = "It leaves your market drop-down on this account. Nothing is traded or closed, and you can add it back any time.",
            confirm = "Remove market",
            onConfirm = { asking = null; onRemove(sym) },
            onDismiss = { asking = null },
        )
    }
}
