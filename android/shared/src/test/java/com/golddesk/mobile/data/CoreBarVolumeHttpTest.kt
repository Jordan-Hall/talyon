package com.golddesk.mobile.data
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.*
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Test
import org.junit.Assert.*
class CoreBarVolumeHttpTest {
 @Test fun nativeBarsKeepGenuineZeroVolumeAndRefuseMissingVolume()=runBlocking {
  val server=MockWebServer();server.start()
  try {
   val client=CoreClient(server.url("/").toString(),"local-fixture-token")
   server.enqueue(MockResponse().setHeader("Content-Type","application/json").setBody("""[{"time":1700000000,"open":1,"high":2,"low":0.5,"close":1.5,"volume":0}]"""))
   val bar=client.bars("XAUUSD","H1",3).single();assertEquals(0.0,bar.volume,0.0)
   val encoded=client.json.encodeToJsonElement(CoreBar.serializer(),bar).jsonObject;assertEquals(0.0,encoded.getValue("volume").jsonPrimitive.double,0.0)
   val request=server.takeRequest();assertEquals("/bars?symbol=XAUUSD&tf=H1&count=3",request.path)
   server.enqueue(MockResponse().setHeader("Content-Type","application/json").setBody("""[{"time":1700000000,"open":1,"high":2,"low":0.5,"close":1.5}]"""))
   try{client.bars("XAUUSD","H1",3);fail("Missing source volume must not become zero.")}catch(_:SerializationException){}
   server.takeRequest();assertEquals(2,server.requestCount)
  }finally{server.shutdown()}
 }
}
