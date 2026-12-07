package com.golddesk.mobile.orderflow.sources

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flow

/**
 * Rithmic, CQG and Barchart: each needs the vendor's approval of this app (or
 * a login only the vendor issues) before it may connect. The source says so
 * and never opens a connection. docs/ORDERFLOW_GOLD.md has the evidence.
 */
class UnsupportedGoldSource(override val provider: GoldProvider) : GoldSource {
    private val reason = provider.reason ?: "This provider is not available in this app yet."
    private val _status = MutableStateFlow<GoldStatus>(GoldStatus.Unsupported(reason))
    override val status: StateFlow<GoldStatus> = _status

    override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = flow {
        throw GoldSourceException(reason, fatal = true)
    }

    override fun resnapshot() {}
    override fun disconnect() {}
}
