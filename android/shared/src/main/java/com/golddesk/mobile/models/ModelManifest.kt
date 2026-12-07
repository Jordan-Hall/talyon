package com.golddesk.mobile.models

import com.golddesk.mobile.voice.VoiceFile
import com.google.crypto.tink.subtle.Ed25519Verify
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.Base64

/** One file of a model in the manifest: the name the app uses, exact size and SHA-256, and (rarely) a different name on the hub. */
@Serializable
data class ManifestFile(val name: String, val size: Long, val sha256: String, val path: String? = null)

@Serializable
data class ManifestModel(val id: String, val version: String, val files: List<ManifestFile>)

@Serializable
data class Manifest(val format: Int = 1, val models: List<ManifestModel>) {
    fun model(id: String): ManifestModel? = models.firstOrNull { it.id == id }
}

/** The key the model manifest must be signed with. Only the public half is here; the private half is in secrets/models/. */
object ModelManifestKey {
    const val PUBLIC_BASE64 = "mE03atRko2yzA+4i9B41jgBRfD720DQjzz+SzLLLeSM="
    fun bytes(): ByteArray = Base64.getDecoder().decode(PUBLIC_BASE64)
}

class ManifestException(message: String) : Exception(message)

/** Parsing and checking the manifest. Anything unsigned, badly signed or malformed is refused whole. */
object ManifestCheck {
    private val json = Json { ignoreUnknownKeys = true }
    private val plainName = Regex("[A-Za-z0-9][A-Za-z0-9._-]{0,127}")
    private val hex64 = Regex("[0-9a-f]{64}")

    /** True when [signature] is a valid Ed25519 signature of exactly [manifest] by [publicKey]. Raw 64 bytes, or those as base64 text. */
    fun signatureValid(manifest: ByteArray, signature: ByteArray, publicKey: ByteArray = ModelManifestKey.bytes()): Boolean {
        val raw = rawSignature(signature) ?: return false
        return try {
            Ed25519Verify(publicKey).verify(raw, manifest)
            true
        } catch (e: java.security.GeneralSecurityException) {
            false
        } catch (e: IllegalArgumentException) {
            false
        }
    }

    private fun rawSignature(signature: ByteArray): ByteArray? {
        if (signature.size == 64) return signature
        return runCatching { Base64.getDecoder().decode(String(signature, Charsets.US_ASCII).trim()) }.getOrNull()?.takeIf { it.size == 64 }
    }

    /** Parses and validates; throws [ManifestException] for anything the app should not act on. */
    fun parse(bytes: ByteArray): Manifest {
        val m = try {
            json.decodeFromString(Manifest.serializer(), String(bytes, Charsets.UTF_8))
        } catch (e: Exception) {
            throw ManifestException("The manifest is not readable.")
        }
        if (m.format != 1) throw ManifestException("Unknown manifest format ${m.format}.")
        if (m.models.map { it.id }.toSet().size != m.models.size) throw ManifestException("A model is listed twice.")
        for (model in m.models) {
            if (model.id.isBlank()) throw ManifestException("A model has no id.")
            if (!ModelVersions.valid(model.version)) throw ManifestException("${model.id}: bad version '${model.version}'.")
            if (model.files.isEmpty()) throw ManifestException("${model.id}: no files.")
            if (model.files.map { it.name }.toSet().size != model.files.size) throw ManifestException("${model.id}: a file is listed twice.")
            for (f in model.files) {
                if (!plainName.matches(f.name) || f.path?.let { !plainName.matches(it) } == true) throw ManifestException("${model.id}: bad file name.")
                if (f.size <= 0) throw ManifestException("${model.id}: ${f.name} has no size.")
                if (!hex64.matches(f.sha256)) throw ManifestException("${model.id}: ${f.name} has a bad checksum.")
            }
        }
        return m
    }

    /** The manifest, or null when the signature does not match or the content is refused. */
    fun parseVerified(manifest: ByteArray, signature: ByteArray, publicKey: ByteArray = ModelManifestKey.bytes()): Manifest? {
        if (!signatureValid(manifest, signature, publicKey)) return null
        return try { parse(manifest) } catch (e: ManifestException) { null }
    }
}

fun ManifestFile.toSpec() = VoiceFile(name, size, sha256, path ?: name)
