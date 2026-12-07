package com.golddesk.mobile

import com.golddesk.mobile.data.CoreClient
import kotlinx.coroutines.*
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.TimeUnit

class HistoryRequestTest {
    @Test fun leavingHistoryCancelsTheReadPromptlyAndOtherScreensRemainResponsive() = runBlocking {
        MockWebServer().use { server ->
            server.enqueue(MockResponse().setBody("[]").setBodyDelay(3, TimeUnit.SECONDS))
            server.enqueue(MockResponse().setBody("{}"))
            val client = CoreClient(server.url("/").toString())
            val history = launch { client.deals(1, 2) }
            withContext(Dispatchers.IO) { assertNotNull(server.takeRequest(2, TimeUnit.SECONDS)) }
            withTimeout(1500) { client.health() }
            withTimeout(1500) { history.cancelAndJoin() }
            assertTrue(history.isCancelled)
            assertEquals(2, server.requestCount)
        }
    }
}
