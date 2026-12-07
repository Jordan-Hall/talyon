package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.HubFollows
import com.golddesk.mobile.hub.HubProvider
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * People at the brand who share charts, and the ones I follow. Following
 * someone shows the charts they share with their followers on my chart: their
 * lines only, never their trades.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PeopleSheet(hub: HubSession, onDismiss: () -> Unit, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var providers by remember { mutableStateOf<List<HubProvider>?>(null) }
    var follows by remember { mutableStateOf<HubFollows?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var round by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf<Long?>(null) }

    LaunchedEffect(round) {
        try {
            providers = hub.client.providers()
            follows = hub.client.follows()
            error = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = sharingError(e)
        }
    }

    fun change(id: Long, name: String, follow: Boolean) {
        if (busy != null) return
        busy = id
        scope.launch {
            try {
                if (follow) hub.charts.follow(id) else hub.charts.unfollow(id)
                onInfo(if (follow) "You follow $name. Charts they share with followers show on yours." else "You no longer follow $name.")
                round++
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = sharingError(e)
            } finally {
                busy = null
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Text("People who share charts", style = MaterialTheme.typography.titleLarge)
            Hint("Follow someone to see the charts they share with their followers. You see their lines, never their trades.")
            error?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                TextButton(onClick = { error = null; round++ }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
            }
            follows?.followers?.takeIf { it > 0 }?.let { n ->
                Hint(if (n == 1L) "1 person follows you." else "$n people follow you.")
            }

            SectionTitle("Sharing charts now")
            val list = providers
            when {
                list == null && error == null -> Hint("Loading…")
                list != null && list.isEmpty() -> Hint("Nobody at ${BuildConfig.BRAND_NAME} is sharing a chart right now. When someone does, they show here.")
            }
            for (p in list.orEmpty()) {
                val name = p.name.ifBlank { "A member" }
                AdminRow(
                    title = name,
                    detail = listOfNotNull(
                        if (p.provider) "Provider" else null,
                        "shares ${p.charts} chart${if (p.charts == 1) "" else "s"}",
                        if (p.following) "✓ you follow them" else null,
                    ).joinToString(" · ").replaceFirstChar { it.uppercase() },
                    trailing = {
                        ActionButton(
                            if (p.following) "Unfollow" else "Follow",
                            Modifier,
                            enabled = busy == null,
                            tag = "follow-${p.id}",
                        ) { change(p.id, name, follow = !p.following) }
                    },
                )
            }

            // People I follow who are not sharing anything right now.
            val sharing = list.orEmpty().map { it.id }.toSet()
            val quiet = follows?.following.orEmpty().filter { it.id !in sharing }
            if (quiet.isNotEmpty()) {
                SectionTitle("You follow")
                for (o in quiet) {
                    val name = o.name.ifBlank { "A member" }
                    AdminRow(
                        title = name,
                        detail = "Not sharing a chart right now",
                        trailing = {
                            ActionButton("Unfollow", Modifier, enabled = busy == null, tag = "unfollow-${o.id}") { change(o.id, name, follow = false) }
                        },
                    )
                }
            }
        }
    }
}
