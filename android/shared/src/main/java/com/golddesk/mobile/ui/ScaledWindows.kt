@file:OptIn(ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SheetState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.window.DialogProperties

/*
 * Sheets, dialogs and menus open in a window of their own, and a new window
 * starts again from the phone's own density: everything in them was drawn a
 * third larger than the page behind, so sheets ran off the screen. These keep
 * the app's scale. Use them, never the ones in material3, which is why they
 * carry the same names: a file in this package that does not import the
 * material3 one gets these. A call with a parameter missing here silently
 * goes to material3 instead: add the parameter, do not leave it.
 */

@Composable
private fun AtScale(density: Density, content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalDensity provides density, content = content)

/** Small text on full-size tap targets, for menu rows and dialog buttons. */
private fun forTaps(density: Density) = Density(density.density / DENSITY_SCALE, density.fontScale * DENSITY_SCALE)

private fun atScale(density: Density, content: (@Composable () -> Unit)?): (@Composable () -> Unit)? =
    content?.let { { AtScale(density, it) } }

@Composable
internal fun ModalBottomSheet(
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    sheetState: SheetState = rememberModalBottomSheetState(),
    containerColor: Color = MaterialTheme.colorScheme.surface,
    contentColor: Color = MaterialTheme.colorScheme.onSurface,
    content: @Composable ColumnScope.() -> Unit,
) {
    val density = LocalDensity.current
    androidx.compose.material3.ModalBottomSheet(onDismissRequest = onDismissRequest, modifier = modifier, sheetState = sheetState, containerColor = containerColor, contentColor = contentColor,
        // The sides too, not only the bottom: held on its side, a phone has its buttons or its camera there.
        contentWindowInsets = { WindowInsets.systemBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom) }) {
        CompositionLocalProvider(LocalDensity provides density) { content() }
    }
}

@Composable
internal fun AlertDialog(
    onDismissRequest: () -> Unit,
    confirmButton: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    dismissButton: (@Composable () -> Unit)? = null,
    icon: (@Composable () -> Unit)? = null,
    title: (@Composable () -> Unit)? = null,
    text: (@Composable () -> Unit)? = null,
    containerColor: Color = MaterialTheme.colorScheme.surface,
    properties: DialogProperties = DialogProperties(),
) {
    val density = LocalDensity.current
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismissRequest, confirmButton = { AtScale(forTaps(density), confirmButton) }, modifier = modifier,
        dismissButton = atScale(forTaps(density), dismissButton), icon = atScale(density, icon), title = atScale(density, title), text = atScale(density, text),
        containerColor = containerColor, properties = properties,
    )
}

@Composable
internal fun DropdownMenu(expanded: Boolean, onDismissRequest: () -> Unit, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val density = forTaps(LocalDensity.current)
    androidx.compose.material3.DropdownMenu(expanded = expanded, onDismissRequest = onDismissRequest, modifier = modifier) {
        CompositionLocalProvider(LocalDensity provides density) { content() }
    }
}

/** A full window dialog at the app's scale. */
@Composable
internal fun Dialog(onDismissRequest: () -> Unit, properties: DialogProperties = DialogProperties(), content: @Composable () -> Unit) {
    val density = LocalDensity.current
    androidx.compose.ui.window.Dialog(onDismissRequest, properties) { AtScale(density, content) }
}
