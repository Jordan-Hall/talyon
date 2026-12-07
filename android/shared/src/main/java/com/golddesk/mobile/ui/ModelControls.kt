package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.models.ModelDef
import com.golddesk.mobile.models.ModelStatus
import com.golddesk.mobile.models.ModelSync
import com.golddesk.mobile.models.ModelSyncState
import kotlinx.coroutines.launch

/**
 * The state of one downloadable model and its buttons: Not downloaded / Downloading x% / Ready (version) /
 * Update pending. Download starts the background sync (it carries on if the app is closed); a pending update
 * installs itself later on Wi-Fi.
 */
@Composable
internal fun ColumnScope.ModelControls(
    def: ModelDef,
    tagPrefix: String,
    removeLabel: String,
    onRemove: suspend () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snap by ModelSyncState.snapshot.collectAsState()
    val status = remember(snap, def) { ModelSync.status(context, def, snap) }
    var mobileData by remember { mutableStateOf(false) }

    KeyValue("Status", status.words())
    snap.errors[def.id]?.let { Hint(it, Modifier.testTag("$tagPrefix-message")) }
    when (status) {
        is ModelStatus.Downloading -> {
            if (status.total > 0 && !status.waiting) LinearProgressIndicator(progress = { status.percent / 100f }, modifier = Modifier.fillMaxWidth())
            else LinearProgressIndicator(Modifier.fillMaxWidth())
            if (!status.waiting) Hint(AssistantWords.progress(status.done, status.total))
            ActionButton("Pause", Modifier.fillMaxWidth(), tag = "$tagPrefix-pause") { ModelSync.pause(context, def) }
        }
        is ModelStatus.Ready, is ModelStatus.UpdatePending -> {
            if (status is ModelStatus.UpdatePending) Hint("The new version downloads by itself on Wi-Fi when the battery is not low. Your current version keeps working until then.")
            ActionButton(removeLabel, Modifier.fillMaxWidth(), danger = true, tag = "$tagPrefix-remove") {
                scope.launch { onRemove(); ModelSync.optOut(context, def); onInfo("Removed. The space is free again.") }
            }
        }
        ModelStatus.NotDownloaded -> {
            SwitchLine("Use mobile data", "Off: the download waits for Wi-Fi.", mobileData) { mobileData = it }
            val partial = remember(snap) { ModelSync.store(context, def).bytesOnDisk() > 0 }
            ActionButton(if (partial) "Resume download" else "Download", Modifier.fillMaxWidth(), tag = "$tagPrefix-download") {
                ModelSync.startUser(context, def, mobileData)
            }
        }
    }
}
