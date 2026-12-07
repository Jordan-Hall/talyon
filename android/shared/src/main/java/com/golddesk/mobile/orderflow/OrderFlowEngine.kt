package com.golddesk.mobile.orderflow

import com.golddesk.mobile.engine.EngineNative
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The on-phone order-flow engine through JNI. Every call runs on a worker
 * dispatcher, so none can be made on the UI thread by accident.
 */
object OrderFlowEngine {
    internal var dispatcher: CoroutineDispatcher = Dispatchers.Default

    fun available(): Boolean = EngineNative.available()

    /** Footprint, profile or bar merging over bar frames; JSON in, JSON out. */
    suspend fun evaluate(input: String): String = withContext(dispatcher) {
        check(EngineNative.available()) { "Order-flow studies are not in this build" }
        EngineNative.orderflowEvaluate(input)
    }

    /** A new device session; [close] it when done. */
    suspend fun open(configJson: String): OrderFlowDeviceSession = withContext(dispatcher) {
        check(EngineNative.available()) { "The order-flow engine is not in this build" }
        val handle = EngineNative.orderflowSessionNew(configJson)
        check(handle != 0L) { "The order-flow engine refused its settings" }
        OrderFlowDeviceSession(handle)
    }
}

/** An engine session as the gold runner uses it; a fake in tests. */
interface OrderFlowSessionPort {
    suspend fun meta(): String
    suspend fun push(msgJson: String): String
    suspend fun advance(nowMs: Long): String
    suspend fun close()
}

/**
 * One engine session on the phone. Calls are one at a time; once closed,
 * every call fails with a plain message instead of handing native code a
 * freed handle.
 */
class OrderFlowDeviceSession internal constructor(handle: Long) : OrderFlowSessionPort {
    private val mutex = Mutex()
    @Volatile private var handle: Long = handle

    val closed: Boolean get() = handle == 0L

    override suspend fun meta(): String = call { EngineNative.orderflowSessionMeta(it) }

    override suspend fun push(msgJson: String): String = call { EngineNative.orderflowSessionPush(it, msgJson) }

    override suspend fun advance(nowMs: Long): String = call { EngineNative.orderflowSessionAdvance(it, nowMs) }

    /** Frees the native session; closing twice is harmless. */
    override suspend fun close() {
        mutex.withLock {
            val h = handle
            if (h == 0L) return
            handle = 0L
            withContext(OrderFlowEngine.dispatcher) { EngineNative.orderflowSessionFree(h) }
        }
    }

    private suspend fun call(block: (Long) -> String): String = mutex.withLock {
        val h = handle
        check(h != 0L) { "This order-flow session has been closed" }
        withContext(OrderFlowEngine.dispatcher) { block(h) }
    }
}
