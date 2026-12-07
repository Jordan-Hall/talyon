package com.golddesk.mobile.hub
import java.io.InputStream
class JournalScreenshot(val bytes:ByteArray,declared:String="") {
 val mime:String
 init {
  require(bytes.isNotEmpty()&&bytes.size<=MAX_BYTES){"Choose an image up to 2 MB."}
  mime=when {
   bytes.size>=8&&bytes.copyOfRange(0,8).contentEquals(byteArrayOf(137.toByte(),80,78,71,13,10,26,10))->"image/png"
   bytes.size>=3&&bytes[0]==255.toByte()&&bytes[1]==216.toByte()&&bytes[2]==255.toByte()->"image/jpeg"
   bytes.size>12&&String(bytes,0,4,Charsets.US_ASCII)=="RIFF"&&String(bytes,8,4,Charsets.US_ASCII)=="WEBP"->"image/webp"
   else->error("Choose a PNG, JPEG or WebP image.")
  }
  val actual=declared.substringBefore(';').trim().lowercase().let {if(it=="image/jpg")"image/jpeg" else it}
  require(actual.isEmpty()||actual=="application/octet-stream"||actual==mime){"The selected file type does not match its bytes."}
 }
 companion object {
  const val MAX_BYTES=2*1024*1024
  fun read(stream:InputStream,declared:String=""):JournalScreenshot {
   val output=java.io.ByteArrayOutputStream();val buffer=ByteArray(16384)
   while(output.size()<=MAX_BYTES){val n=stream.read(buffer,0,minOf(buffer.size,MAX_BYTES+1-output.size()));if(n<0)break;if(n>0)output.write(buffer,0,n)}
   return JournalScreenshot(output.toByteArray(),declared)
  }
 }
}
