package com.golddesk.mobile.models

import com.golddesk.mobile.voice.MoonshineConfig
import com.golddesk.mobile.voice.TinyVocaConfig
import com.golddesk.mobile.voice.VoiceFile

/**
 * A model the phone can hold: its manifest id, where it lives under filesDir, and the version pinned in the app
 * (the built-in fallback: what a phone that cannot reach the manifest downloads, exactly as before the manifest).
 * The app looks files up by [VoiceFile.name], so a manifest entry must provide every one of those names.
 *
 * The assistant model (engine/ModelConfig.kt, off since 15 Nov) is not here: it has its own downloader and one
 * pinned file name. Add it once it is offered.
 */
data class ModelDef(
    val id: String,
    val title: String,
    val dirName: String,
    val builtinVersion: String,
    val builtinFiles: List<VoiceFile>,
    /** Shown when the hub does not have the files yet (404) and nothing is on the phone. */
    val notOnHub: String = "$title is not available yet.",
) {
    val requiredNames: Set<String> get() = builtinFiles.map { it.name }.toSet()
}

object ModelCatalog {
    val TINY_VOCA = ModelDef("tiny-voca", "Offline voice", "voice", "1", TinyVocaConfig.FILES)
    val MOONSHINE = ModelDef("moonshine", "Offline listening", "listening", "1", MoonshineConfig.FILES, MoonshineConfig.NOT_AVAILABLE)
    val ALL = listOf(TINY_VOCA, MOONSHINE)
    fun byId(id: String): ModelDef? = ALL.firstOrNull { it.id == id }
}
