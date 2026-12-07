package com.golddesk.mobile.orderflow.sources

import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.net.UnknownHostException
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLException

/**
 * dxFeed through dxLink, from this phone straight to the member's dxFeed
 * address with the member's own token. The token goes only to that address,
 * inside the encrypted connection, and is never logged.
 */
class DxLinkSource(
    private val client: OkHttpClient = defaultClient,
    private val clock: () -> Long = System::currentTimeMillis,
    /** How often a KEEPALIVE goes out; well inside the 60 s both sides agree. */
    private val keepaliveMs: Long = 20_000,
    /** Messages held for the runner before this phone is "behind" and starts again. */
    private val bufferSize: Int = 20_000,
) : GoldSource {
    override val provider = GoldProvider.DXFEED
    private val _status = MutableStateFlow<GoldStatus>(GoldStatus.Idle)
    override val status: StateFlow<GoldStatus> = _status

    private class Open(val ws: WebSocket, val book: DxOrderBook, val symbol: String, val source: String)
    @Volatile private var open: Open? = null

    override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = callbackFlow {
        val endpoint = credentials["endpoint"].trim()
        val token = credentials["token"].trim()
        val orderSource = credentials["order_source"].trim().ifBlank { "glbx" }
        if (!endpoint.startsWith("wss://", ignoreCase = true)) {
            val why = "The dxLink address must start with wss:// (a secure connection)."
            _status.value = GoldStatus.Failed(why)
            close(GoldSourceException(why, fatal = true))
            awaitClose {}
            return@callbackFlow
        }
        val symbol = contract.dxFeedSymbol
        val market = contract.market
        val book = DxOrderBook(market.decimals)
        val decoder = DxLinkDecoder()
        var authorized = false
        var subscribed = false
        _status.value = GoldStatus.Connecting

        fun fail(why: String, fatal: Boolean = false) {
            _status.value = GoldStatus.Failed(why)
            close(GoldSourceException(why, fatal))
        }

        fun emit(m: GoldMsg) {
            // Never drop book changes quietly: a book missing one is wrong
            // from then on. Fall behind, and the runner resets and starts again.
            if (trySend(m).isFailure && !isClosedForSend) fail("This phone fell behind the ${market.label} feed, so it is starting again.")
        }

        val listener = object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                _status.value = GoldStatus.SigningIn
                webSocket.send(DxLink.setup())
                if (token.isNotEmpty()) webSocket.send(DxLink.auth(token))
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                val now = clock()
                when (val m = decoder.decode(text)) {
                    is DxIn.AuthState -> if (m.authorized && !authorized) {
                        authorized = true
                        _status.value = GoldStatus.Subscribing
                        webSocket.send(DxLink.channelRequest())
                    } else if (!m.authorized && token.isEmpty()) {
                        fail("dxFeed asks for a token. Add yours and try again.", fatal = true)
                    }
                    is DxIn.ChannelOpened -> if (m.channel == DxLink.FEED_CHANNEL && !subscribed) {
                        subscribed = true
                        webSocket.send(DxLink.feedSetup())
                        webSocket.send(DxLink.subscribe(symbol, orderSource))
                        open = Open(webSocket, book, symbol, orderSource)
                    }
                    is DxIn.ChannelClosed -> if (m.channel == DxLink.FEED_CHANNEL) fail("dxFeed closed the ${market.label} feed.")
                    is DxIn.Error -> when (m.kind) {
                        "UNAUTHORIZED" -> fail("dxFeed did not accept your token for this data. Check the token and that your subscription includes ${market.exchange}.", fatal = true)
                        "UNSUPPORTED_PROTOCOL" -> fail("dxFeed does not support this app's dxLink version.", fatal = true)
                        else -> fail("dxFeed reported a problem: " + m.message.take(200))
                    }
                    is DxIn.FeedData -> {
                        if (_status.value != GoldStatus.Live) _status.value = GoldStatus.Live
                        for (e in m.events) {
                            if (e.symbol != symbol) continue
                            when (e) {
                                is DxEvent.Quote -> if (e.bid.isFinite() && e.ask.isFinite() && e.bid > 0 && e.ask >= e.bid) emit(GoldMsg.Quote(now, e.bid, e.ask))
                                is DxEvent.TimeAndSale -> DxConvert.trade(e, now, market.decimals)?.let(::emit)
                                is DxEvent.Order -> book.apply(e, now)?.let(::emit)
                            }
                        }
                    }
                    else -> {}
                }
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
                fail(if (!authorized) "dxFeed closed the connection before signing in: check your token." else "dxFeed closed the connection.")
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                if (!isClosedForSend) fail("dxFeed closed the connection.")
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                fail(plain(t, response?.code))
            }
        }

        val ws = client.newWebSocket(Request.Builder().url(endpoint).build(), listener)
        val keepalive = launch {
            while (true) {
                delay(keepaliveMs)
                ws.send(DxLink.keepalive())
            }
        }
        awaitClose {
            keepalive.cancel()
            if (open?.ws === ws) open = null
            ws.close(1000, null)
            if (_status.value !is GoldStatus.Failed) _status.value = GoldStatus.Idle
        }
    }.buffer(bufferSize)

    override fun resnapshot() {
        val o = open ?: return
        o.book.reset()
        for (m in DxLink.resubscribeOrders(o.symbol, o.source)) o.ws.send(m)
    }

    override fun disconnect() {
        open?.ws?.close(1000, null)
        open = null
    }

    companion object {
        /**
         * Its own client: no interceptors from elsewhere in the app see these
         * frames or the token. OkHttp's ping keeps the socket honest; dxLink's
         * own KEEPALIVE keeps the session.
         */
        val defaultClient: OkHttpClient by lazy {
            OkHttpClient.Builder()
                .connectTimeout(15, TimeUnit.SECONDS)
                .readTimeout(0, TimeUnit.SECONDS)
                .pingInterval(30, TimeUnit.SECONDS)
                .build()
        }

        fun plain(t: Throwable, httpCode: Int?): String = when {
            httpCode == 401 || httpCode == 403 -> "dxFeed refused this connection: check your token."
            httpCode == 404 -> "There is no dxLink service at that address. Check it."
            t is UnknownHostException -> "Could not find that dxLink address. Check it, and that this phone is online."
            t is SSLException -> "The secure connection to dxFeed failed."
            else -> "Lost the connection to dxFeed."
        }
    }
}
