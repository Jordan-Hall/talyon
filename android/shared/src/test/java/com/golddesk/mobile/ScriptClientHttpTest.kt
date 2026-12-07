package com.golddesk.mobile

import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.Assert.*

class ScriptClientHttpTest {
    private val server=MockWebServer()
    @Before fun up()=server.start()
    @After fun down()=server.shutdown()
    private val payload="""{"source":"plot(volume)","inputs":{"enabled":false,"period":0},"symbol":"XAUUSD","tf":"M1","bars":[{"time":10,"open":2,"high":3,"low":1,"close":2,"volume":123}]}"""
    @Test fun isolatedScriptRunnerOnlyPostsReviewedChartDataWithoutBrokerStateOrMutation()=runBlocking {
        server.enqueue(MockResponse().setResponseCode(200).setBody("""{"plots":[],"drawings":[],"error":null}"""))
        val result=CoreClient(server.url("/").toString().trimEnd('/'),"local-token").runChartScript(payload)
        assertTrue(result.contains("plots"));val request=server.takeRequest()
        assertEquals("POST",request.method);assertEquals("/scripts/run",request.path);assertEquals(payload,request.body.readUtf8())
        assertEquals(1,server.requestCount)
    }
    @Test fun runnerFailureIsNotReplayedAndBrokerCommandFieldsAreRejectedBeforeHttp()=runBlocking {
        val client=CoreClient(server.url("/").toString().trimEnd('/'))
        try {client.runChartScript(payload.dropLast(1)+",\"command\":\"buy\"}");fail("forged command must fail")}catch(_:IllegalArgumentException){}
        assertEquals(0,server.requestCount)
        server.enqueue(MockResponse().setResponseCode(401).setBody("""{"error":"unauthorized"}"""))
        try {client.runChartScript(payload);fail("401 must fail")}catch(_:CoreError){}
        assertEquals(1,server.requestCount);assertEquals("/scripts/run",server.takeRequest().path)
    }
}
