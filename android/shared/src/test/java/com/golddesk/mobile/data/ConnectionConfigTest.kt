package com.golddesk.mobile.data

import java.nio.file.Files
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class ConnectionConfigTest {
    private fun native(server: String = "Broker-Demo", login: Long = 42): TradingAccount {
        val profile = """{"client_build":6182,"server_build":5830,"environment":"synthetic","account":{"login":$login,"server":"$server","mode":"demo"}}"""
        return ConnectionConfig.importNative("""{"address":"broker.example:443","profile":$profile}""")
            .copy(mtPassword = "test-only")
    }

    @Test fun brandModesAreExplicit() {
        assertEquals(setOf(ConnectionMode.REMOTE, ConnectionMode.NATIVE, ConnectionMode.WEBTERM), ConnectionMode.available(false).toSet())
        assertEquals(3, ConnectionMode.available(true).size)
    }

    @Test fun sameLoginOnDifferentServersKeepsSeparateStores() {
        val first = native()
        assertNotEquals(first.storageKey, native("Other-Demo").storageKey)
        assertNotEquals(first.storageKey, native(login = 43).storageKey)
        assertNotEquals(first.storageKey, first.copy(connectionMode = ConnectionMode.WEBTERM).storageKey)
        assertEquals(first.storageKey, first.copy(id = "renamed", name = "My account", mtPassword = "rotated").storageKey)
        assertEquals(first, Accounts.parse(Accounts.serialise(listOf(first))).single())
    }

    @Test fun nativeProfileCannotBeReusedWithDifferentLoginOrServer() {
        val account = native()
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(mtLogin = 43)) }
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(mtServer = "Other")) }
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(nativeAddress = "user:secret@broker.example:443")) }
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(nativeProfile = account.nativeProfile.replace("6182", "6183"))) }
    }

    @Test fun nativeHostUsesNativeTransportAndRequiresFreshArm() {
        val dir = Files.createTempDirectory("native-connection").toFile()
        try {
            val config = ConnectionConfig.host(native(), dir, "phone-test", "local-token", false)
            val transport = config.getValue("transport").jsonObject
            assertEquals("mt5_native", transport.getValue("kind").jsonPrimitive.content)
            assertEquals(42, transport.getValue("login").jsonPrimitive.int)
            assertEquals(true, config.getValue("require_fresh_arm").jsonPrimitive.boolean)
            // An update or a crash restart keeps what the owner armed; only a stop,
            // a pause or a first run asks for a fresh arm (29 Nov).
            val restarted = ConnectionConfig.host(native(), dir, "phone-test", "local-token", false, requireFreshArm = false)
            assertEquals(false, restarted.getValue("require_fresh_arm").jsonPrimitive.boolean)
            assertTrue(java.io.File(transport.getValue("login_profile_path").jsonPrimitive.content).isFile)
            assertFalse(transport.containsKey("url"))
            assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.host(native().copy(mtPassword = ""), dir, "phone", "token", false) }
            val bridge = TradingAccount("bridge", "Bridge", bridgeUrl = "http://localhost:8702", connectionMode = ConnectionMode.BRIDGE)
            assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.host(bridge, dir, "phone", "token", false) }
            assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.host(bridge, dir, "phone", "token", true) }
        } finally { dir.deleteRecursively() }
    }

    @Test fun aWrongImportFileSaysWhatIsWrongAndWhatToDo() {
        val profile = """{"client_build":6182,"server_build":5830,"environment":"synthetic","account":{"login":42,"server":"Broker-Demo","mode":"demo"}}"""
        fun reason(text: String) = assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.importNative(text) }.message.orEmpty()
        assertTrue(reason("not json at all").contains("export_native_connection.py"))
        assertTrue(reason(profile).contains("bare login profile"))
        assertTrue(reason("""{"profile":$profile}""").contains("no broker address"))
        assertTrue(reason("""{"address":"broker.example:443","profile":${profile.replace("\"environment\"", "\"f28\":\"x\",\"environment\"")}}""").contains("older version"))
        assertTrue(reason("""{"address":"broker.example:443","profile":${profile.replace("42", "\"forty-two\"")}}""").contains("login is missing"))
        assertTrue(reason("""{"address":"broker.example:443","profile":${profile.replace("6182", "6200")}}""").contains("6200"))
        assertTrue(reason("""{"address":"broker.example:443","profile":${profile.replace(",\"environment\":\"synthetic\"", "")}}""").contains("missing environment"))
        assertEquals(42, ConnectionConfig.importNative("﻿{\"address\":\"broker.example:443\",\"profile\":$profile}").mtLogin)
    }

    @Test fun aNativeAccountWithoutConnectionDetailsAsksForABrandSignIn() {
        val bare = TradingAccount("n", "Native", mtLogin = 42, mtServer = "Broker-Demo", mtPassword = "x", connectionMode = ConnectionMode.NATIVE)
        val reason = assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(bare) }.message.orEmpty()
        assertTrue(reason, reason.contains("Sign in to"))
        assertFalse(reason, reason.contains("export_native_connection.py"))
    }

    @Test fun nativeAddressMayListSeveralAccessPoints() {
        val account = native().copy(nativeAddress = "a.broker.example:443, b.broker.example:701,c.broker.example:700")
        ConnectionConfig.validate(account)
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(nativeAddress = "a.broker.example:443,")) }
        assertThrows(IllegalArgumentException::class.java) { ConnectionConfig.validate(account.copy(nativeAddress = "a.broker.example:443,user:pw@b.example:1")) }
    }

    @Test fun anImportedNativeAccountCanAlsoRunOnTheWebTerminal() {
        val account = native()
        assertEquals(listOf(ConnectionMode.WEBTERM, ConnectionMode.NATIVE), account.switchableModes(true))
        assertEquals(emptyList<ConnectionMode>(), account.copy(mtPassword = "").switchableModes(true))
        val webterm = account.copy(connectionMode = ConnectionMode.WEBTERM)
        ConnectionConfig.validate(webterm)
        assertNotEquals(account.storageKey, webterm.storageKey)
    }

    @Test fun legacyDirectAccountsAreNotTerminalSwitches() {
        val old = Accounts.parse("""[{"id":"mt5-42","name":"Demo","mtLogin":42,"mtServer":"Broker-Demo","mtPassword":"test"}]""").single()
        assertEquals(ConnectionMode.WEBTERM, old.mode)
        assertFalse(old.sharesTerminal)
    }

    @Test fun remoteIdentityMustMatchBothAccountAndServer() {
        val client = CoreClient("http://localhost", "token", native())
        client.verifyAccount(CoreState(login = 42, server = "Broker-Demo"))
        assertThrows(IllegalStateException::class.java) { client.verifyAccount(CoreState(login = 42, server = "Other")) }
        assertThrows(IllegalStateException::class.java) { client.verifyAccount(CoreState(login = 43, server = "Broker-Demo")) }
    }
}
