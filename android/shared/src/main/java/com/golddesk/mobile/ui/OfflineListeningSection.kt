package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.golddesk.mobile.models.ModelCatalog
import com.golddesk.mobile.voice.MoonshineConfig
import com.golddesk.mobile.voice.OfflineListening
import com.golddesk.mobile.voice.SpeechInputMode
import com.golddesk.mobile.voice.SpeechInputSettings

/** Offline listening, the second item of the Offline voice page: its state and Download (Wi-Fi unless allowed) or Remove. */
@Composable
internal fun ColumnScope.OfflineListeningSection(onInfo: (String) -> Unit) {
    val listening = OfflineListening.of(LocalContext.current)
    Gap(16)
    SectionTitle(MoonshineConfig.title())
    Hint(MoonshineConfig.WHAT)
    Hint(MoonshineConfig.LICENCE_NOTE)
    val context = LocalContext.current
    var alwaysOffline by remember { mutableStateOf(SpeechInputSettings.mode(context) == SpeechInputMode.OFFLINE) }
    SwitchLine(
        "Offline voice input",
        "On: the mic always listens with this model, even when the phone has its own recogniser. Off (automatic): the phone's own first, this only when it has none.",
        alwaysOffline,
    ) { on ->
        alwaysOffline = on
        SpeechInputSettings.setMode(context, if (on) SpeechInputMode.OFFLINE else SpeechInputMode.AUTOMATIC)
    }
    ModelControls(ModelCatalog.MOONSHINE, "listening", "Remove", { listening.remove() }, onInfo)
}
