package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics

/**
 * A page over the whole app, drawn in the app's own window. A Dialog has a
 * window of its own, which on phones with the three-button bar was measured
 * taller than the screen: the replay's play button sat under the buttons.
 */
internal object FullPages {
    internal class Page(val title: String, val onClose: () -> Unit, val content: @Composable () -> Unit)
    var open by mutableStateOf<Page?>(null)
}

/** Shows [content] over the app for as long as this is composed. Back closes it. */
@Composable
internal fun FullPage(title: String, onClose: () -> Unit, content: @Composable () -> Unit) {
    val close by rememberUpdatedState(onClose)
    val body by rememberUpdatedState(content)
    val page = remember(title) { FullPages.Page(title, { close() }) { body() } }
    DisposableEffect(page) {
        FullPages.open = page
        onDispose { if (FullPages.open === page) FullPages.open = null }
    }
}

/** Where a [FullPage] is drawn: once, last, inside the app lock. */
@Composable
internal fun FullPageHost() {
    val page = FullPages.open ?: return
    BackHandler(onBack = page.onClose)
    Surface(
        Modifier.fillMaxSize().semantics { paneTitle = page.title }.pointerInput(Unit) {},
        color = MaterialTheme.colorScheme.background,
    ) { Box(Modifier.fillMaxSize().safeDrawingPadding()) { page.content() } }
}
