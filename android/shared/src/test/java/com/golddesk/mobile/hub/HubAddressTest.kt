package com.golddesk.mobile.hub

import com.golddesk.mobile.BuildConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The app never asks where its hub is: it is built in, and only a debug build may point elsewhere. */
class HubAddressTest {
    private val live = "https://api.talyon.example"

    @Test fun everyBuildCarriesAHub() {
        // Open-source builds leave HUB_URL blank until a self-hosted hub or Brand Pack sets TALYON_HUB_URL.
        assertTrue(BuildConfig.HUB_URL.isEmpty() || BuildConfig.HUB_URL.startsWith("https://"))
        assertFalse(BuildConfig.HUB_URL.endsWith("/"))
    }

    @Test fun aFreshInstallUsesTheBuiltInHub() {
        assertEquals(HubAddress.Resolved(live, false), HubAddress.resolve("$live/", developer = false, stored = null))
        assertEquals(HubAddress.Resolved(live, false), HubAddress.resolve(live, developer = true, stored = null))
    }

    @Test fun aReleaseBuildForgetsAnAddressAnOlderVersionStored() {
        val r = HubAddress.resolve(live, developer = false, stored = "https://old-hub.example.com")
        assertEquals(live, r.url)
        assertTrue(r.clearStored)
        // An empty one left by the old "leave it empty" field goes too.
        assertTrue(HubAddress.resolve(live, developer = false, stored = "").clearStored)
    }

    @Test fun aDebugBuildKeepsItsDeveloperHub() {
        val r = HubAddress.resolve(live, developer = true, stored = "https://staging.example.com/")
        assertEquals("https://staging.example.com", r.url)
        assertFalse(r.clearStored)
    }

    @Test fun aDebugBuildIgnoresAnUnusableAddress() {
        assertEquals(live, HubAddress.resolve(live, developer = true, stored = "").url)
        assertEquals(live, HubAddress.resolve(live, developer = true, stored = "not a url").url)
    }
}
