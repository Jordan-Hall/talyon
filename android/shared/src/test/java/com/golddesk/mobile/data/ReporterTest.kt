package com.golddesk.mobile.data

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.EOFException
import java.net.ConnectException
import java.net.SocketException

class ReporterTest {
    @Test
    fun transientLoopbackDisconnectsAreIdentified() {
        assertTrue(Reporter.isTransientLoopbackFailure(ConnectException("Failed to connect to /127.0.0.1:45657")))
        assertTrue(Reporter.isTransientLoopbackFailure(SocketException("Connection reset by peer 127.0.0.1:50123")))
        assertTrue(Reporter.isTransientLoopbackFailure(RuntimeException("wrapper", ConnectException("Failed to connect to localhost/127.0.0.1:45657"))))
        assertTrue(Reporter.isTransientLoopbackFailure(EOFException("unexpected end of stream on 127.0.0.1")))
    }

    @Test
    fun remoteAndNonSocketErrorsAreNotSuppressed() {
        assertFalse(Reporter.isTransientLoopbackFailure(ConnectException("Failed to connect to api.talyon.example/203.0.113.10:443")))
        assertFalse(Reporter.isTransientLoopbackFailure(IllegalStateException("Failed to connect to /127.0.0.1:45657")))
        assertFalse(Reporter.isTransientLoopbackFailure(RuntimeException("Broker rejected order")))
        assertFalse(Reporter.isTransientLoopbackFailure(null))
    }
}
