package com.golddesk.mobile.engine

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext

/**
 * The on-device language model (llama.cpp through libgdllm, CPU only). Every
 * call runs off the main thread, one at a time. Cancelling the coroutine
 * stops generation within a token or two.
 */
object LocalModel {
    private val loaded: Boolean by lazy { runCatching { System.loadLibrary("gdllm") }.isSuccess }

    /** One native call at a time; the model is not for parallel use. */
    private val dispatcher = Dispatchers.Default.limitedParallelism(1)

    /** False where the library is missing (a build without it, or a plain JVM test). */
    val available: Boolean get() = loaded

    private external fun nativeLoad(path: String, threads: Int): Long
    private external fun nativeGenerate(handle: Long, prompt: String, grammar: String, maxTokens: Int, temperature: Float): String
    private external fun nativeCancel(handle: Long)
    private external fun nativeUnload(handle: Long)

    /** Loads the model file; returns a handle, or 0 when it could not be loaded. */
    suspend fun load(path: String, nThreads: Int = ModelConfig.THREADS): Long = withContext(dispatcher) {
        if (!available) 0L else nativeLoad(path, nThreads)
    }

    /** Runs the model on [prompt]; [grammar] (GBNF, root rule `root`) constrains the output when not empty. */
    suspend fun generate(
        handle: Long,
        prompt: String,
        grammar: String = "",
        maxTokens: Int = 200,
        temperature: Float = 0.1f,
    ): String = coroutineScope {
        require(handle != 0L) { "the model is not loaded" }
        val work = async(dispatcher) { nativeGenerate(handle, prompt, grammar, maxTokens, temperature) }
        try {
            work.await()
        } catch (e: CancellationException) {
            nativeCancel(handle)
            throw e
        }
    }

    suspend fun unload(handle: Long) {
        if (handle == 0L) return
        withContext(dispatcher) { nativeUnload(handle) }
    }
}
