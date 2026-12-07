package com.golddesk.mobile.hub

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A one-time password from staff must be replaced before the hub opens anything else. */
class OneTimePasswordTest {
    private fun login(flag: String) = """{"access_token":"a","access_expires_in":900,"refresh_token":"r","refresh_expires_in":86400,
        "user":{"id":7,"tenant_id":"talyon","email":"new@example.invalid","role":"customer"$flag}}"""

    @Test fun signInCarriesWhetherTheOneTimePasswordMustBeReplaced() {
        assertTrue(HubJson.decodeFromString(HubTokens.serializer(), login(""","must_change_password":true""")).user.mustChangePassword)
        assertFalse(HubJson.decodeFromString(HubTokens.serializer(), login(""","must_change_password":false""")).user.mustChangePassword)
        // An older hub never sends it: nothing to replace.
        assertFalse(HubJson.decodeFromString(HubTokens.serializer(), login("")).user.mustChangePassword)
    }

    @Test fun theHubsRefusalSaysWhereToChooseOne() {
        assertEquals("Choose your own password first: open Talyon account in the menu.",
            HubWords.error(HubError(403, "password_change_required"), "Talyon"))
        assertTrue(HubWords.error(HubError(403, "missing capability users.view"), "Talyon").startsWith("Not allowed"))
    }
}
