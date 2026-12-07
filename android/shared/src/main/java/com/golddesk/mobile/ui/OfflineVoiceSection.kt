package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import com.golddesk.mobile.models.ModelCatalog
import com.golddesk.mobile.voice.TinyVocaConfig
import com.golddesk.mobile.voice.TinyVocaVoice

/** Fixed words of the offline voice section. */
internal object OfflineVoiceWords {
    const val WHAT = "Reads the assistant's answers aloud when this phone has no offline voice of its own. It runs only on this phone: nothing that is read is sent anywhere."
}

/** Offline voice: size, its state and Download (Wi-Fi unless allowed) or Remove voice. Shown inside the assistant page. */
@Composable
internal fun ColumnScope.OfflineVoiceSection(onInfo: (String) -> Unit, showTitle: Boolean = true) {
    val voice = TinyVocaVoice.of(LocalContext.current)
    if (showTitle) {
        Gap(16)
        SectionTitle(TinyVocaConfig.title())
    } else {
        KeyValue("Size", TinyVocaConfig.title().substringAfter('(').substringBefore(')'))
    }
    Hint(OfflineVoiceWords.WHAT)
    Hint(TinyVocaConfig.LICENCE_NOTE)
    ModelControls(ModelCatalog.TINY_VOCA, "voice", "Remove voice", { voice.remove() }, onInfo)
}
