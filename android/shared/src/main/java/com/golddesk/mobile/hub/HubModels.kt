package com.golddesk.mobile.hub

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive

/**
 * gd-hub's wire types, as crates/talyon-hub serves them (docs/HUB.md).
 * Field names follow the hub's JSON; unknown fields are ignored so a newer
 * hub never breaks an older app.
 */
val HubJson = Json { ignoreUnknownKeys = true; isLenient = true; explicitNulls = false; encodeDefaults = true }

/** `GET /v1/tenants/{id}`: what the sign-in screen shows before anyone signs in. */
@Serializable
data class HubBrand(
    val id: String,
    val name: String,
    val accent: String = "",
    @SerialName("logo_url") val logoUrl: String? = null,
    /** "open": the app may offer sign-up. "closed": staff hand out logins. */
    val registration: String = "closed",
) {
    val signUpOpen: Boolean get() = registration == "open"
}

@Serializable
data class HubTenant(
    val id: String,
    val name: String,
    val accent: String = "",
    val status: String = "active",
    val registration: String = "closed",
    val platform: Boolean = false,
    @SerialName("has_logo") val hasLogo: Boolean = false,
    /** What the brand's owner lets members do with charts. All off unless the owner turns them on. */
    val switches: HubSwitches = HubSwitches(),
)

/** A brand's switches (`tenant.switches`). The hub reads them on every request. */
@Serializable
data class HubSwitches(
    /** Members marked as providers may share their charts. */
    @SerialName("providers_can_share") val providersCanShare: Boolean = false,
    /** Every member may share their charts. */
    @SerialName("members_can_share") val membersCanShare: Boolean = false,
    /** A shared chart set to live sends each change to the people watching it. */
    @SerialName("live_streaming") val liveStreaming: Boolean = false,
    /** Members may copy a shared chart's lines onto their own chart. */
    @SerialName("copy_markup") val copyMarkup: Boolean = false,
    // The hub takes the whole set on every change and turns off any switch
    // left out, so every one it has is carried here, even those this app does
    // not show: an owner's change on the phone keeps the rest as they were.
    @SerialName("public_scripts") val publicScripts: Boolean = false,
    /** Members keep a trade journal (docs/HUB.md, Journal). */
    val journal: Boolean = false,
    /** Weekly live calls, with reminders. */
    @SerialName("live_calls") val liveCalls: Boolean = false,
    /** Physical hubs and events, with RSVP. */
    @SerialName("hubs_and_events") val hubsAndEvents: Boolean = false,
    /** "Meet the traders": providers' profiles and learning paths. */
    @SerialName("trader_profiles") val traderProfiles: Boolean = false,
    /** Bitcoin order flow from public exchange feeds on the chart (docs/ORDERFLOW.md). */
    val orderflow: Boolean = false,
    /** The brand's own licensed gold order-flow feed. Carried so an owner's change keeps it. */
    @SerialName("orderflow_gold_hub") val orderflowGoldHub: Boolean = false,
)

/** `GET /v1/me`: who is signed in, and their brand as it is now. */
@Serializable
data class HubMe(
    val user: HubUser,
    val tenant: HubTenant? = null,
    /** The hub serves this member Bitcoin order flow (its allow list or the brand switch). */
    @SerialName("orderflow_btc") val orderflowBtc: Boolean = false,
)

@Serializable
data class HubUser(
    val id: Long,
    @SerialName("tenant_id") val tenantId: String = "",
    val email: String = "",
    val name: String = "",
    /** The role's key: owner, admin, staff, customer, or a custom one. */
    val role: String = "",
    @SerialName("role_name") val roleName: String = "",
    val status: String = "active",
    val telegram: String = "",
    val whatsapp: String = "",
    @SerialName("telegram_id") val telegramId: Long? = null,
    /** "active", or "removed" by staff. */
    @SerialName("member_status") val memberStatus: String = "active",
    @SerialName("created_ms") val createdMs: Long = 0,
    /** Staff marked them as a provider: they may share charts when the brand lets providers. */
    val provider: Boolean = false,
    /** Signed in with a one-time password from staff: the hub opens nothing until they choose their own. */
    @SerialName("must_change_password") val mustChangePassword: Boolean = false,
)

/** A brand's customer with their accounts (`GET /v1/admin/members`). */
@Serializable
data class HubMember(
    val id: Long,
    val email: String = "",
    val name: String = "",
    val status: String = "active",
    val telegram: String = "",
    val whatsapp: String = "",
    @SerialName("member_status") val memberStatus: String = "active",
    val accounts: List<HubAccount> = emptyList(),
    val entitled: Boolean = false,
    @SerialName("telegram_linked") val telegramLinked: Boolean = false,
)

/** A signal group the brand's bot lets members into. */
@Serializable
data class HubBotGroup(
    @SerialName("chat_id") val chatId: Long,
    val title: String = "",
    @SerialName("invite_link") val inviteLink: String = "",
)

@Serializable
data class HubBot(val username: String? = null, val groups: List<HubBotGroup> = emptyList(), val version: Long)

/** What sign-in, sign-up and refresh return. Expiries are seconds from now. */
@Serializable
data class HubTokens(
    @SerialName("access_token") val accessToken: String,
    @SerialName("access_expires_in") val accessExpiresIn: Long,
    @SerialName("refresh_token") val refreshToken: String,
    @SerialName("refresh_expires_in") val refreshExpiresIn: Long,
    val user: HubUser,
    val tenant: HubTenant? = null,
)

/** A password accepted and a second factor owed (docs/HUB.md, Two-step sign-in). */
@Serializable
data class HubChallenge(
    @SerialName("mfa_token") val token: String,
    /** "totp", "email", "recovery": what this account can answer with. */
    val methods: List<String> = emptyList(),
    @SerialName("expires_in") val expiresIn: Long = 600,
)

/** What a sign-in came to: signed in, or a code still needed. */
sealed interface HubSignIn {
    data class Done(val tokens: HubTokens) : HubSignIn
    data class NeedsCode(val challenge: HubChallenge) : HubSignIn
}

/** `GET /v1/me/security`. */
@Serializable
data class HubSecurity(
    val totp: Boolean = false,
    @SerialName("email_codes") val emailCodes: Boolean = false,
    @SerialName("recovery_left") val recoveryLeft: Int = 0,
    @SerialName("email_ready") val emailReady: Boolean = false,
) {
    val twoStep: Boolean get() = totp || emailCodes
}

/** A new authenticator secret: the key to type, and the otpauth:// link an app opens or scans. */
@Serializable
data class HubTotpSetup(val secret: String, val uri: String)

/** A token a member gave to their own AI assistant; its secret is never sent again. */
@Serializable
data class HubAccessToken(
    val id: Long,
    val name: String,
    val scopes: List<String> = emptyList(),
    @SerialName("expires_ms") val expiresMs: Long = 0,
    @SerialName("last_used_ms") val lastUsedMs: Long? = null,
)

@Serializable
internal data class HubRecoveryCodes(@SerialName("recovery_codes") val codes: List<String>? = null)

/** `GET /v1/me/capabilities`, read from the hub's database on each call. */
@Serializable
data class HubCapabilities(
    @SerialName("member_id") val memberId: String = "",
    val role: String = "",
    @SerialName("role_name") val roleName: String = "",
    val owner: Boolean = false,
    val capabilities: List<String> = emptyList(),
    @SerialName("acts_on_other_brands") val actsOnOtherBrands: Boolean = false,
    val tenant: HubTenant? = null,
)

/** An MT5 account registered with the hub. There is no password here, ever. */
@Serializable
data class HubAccount(
    val id: Long,
    @SerialName("user_id") val userId: Long = 0,
    val login: Long,
    val server: String,
    val broker: String = "",
    val mode: String = "real",
    @SerialName("created_ms") val createdMs: Long = 0,
)

/**
 * `POST /v1/accounts`. Exactly these four fields: the hub refuses a body with
 * any key that looks like a password, and this type cannot carry one.
 */
@Serializable
data class NewHubAccount(val login: Long, val server: String, val broker: String = "", val mode: String = "real")

@Serializable
data class HubCall(
    val symbol: String = "",
    /** "buy" | "sell"; null when the message did not say. */
    val side: String? = null,
    val entries: List<Double> = emptyList(),
    @SerialName("entry_is_range") val entryIsRange: Boolean = false,
    val market: Boolean = false,
    val stop: Double? = null,
    @SerialName("hard_stop") val hardStop: Double? = null,
    val targets: List<Double> = emptyList(),
    @SerialName("stop_distance_pips") val stopDistancePips: Double? = null,
    @SerialName("size_multiple") val sizeMultiple: Double = 1.0,
)

/** One signal event: a call, a management message or a cancel (docs/HUB.md). */
@Serializable
data class HubSignal(
    val type: String = "signal",
    val id: Long,
    /** call | management | cancel */
    val kind: String,
    @SerialName("channel_id") val channelId: Long,
    val channel: String = "",
    @SerialName("message_id") val messageId: Long = 0,
    @SerialName("reply_to") val replyTo: Long? = null,
    val edited: Boolean = false,
    val voice: Boolean = false,
    @SerialName("at_ms") val atMs: Long = 0,
    @SerialName("received_ms") val receivedMs: Long = 0,
    val text: String = "",
    val call: HubCall? = null,
    /** Tagged objects: {"type":"set_stop","price":4385}, {"type":"breakeven"}, … */
    val actions: List<JsonObject> = emptyList(),
    val repeat: Boolean = false,
    @SerialName("reference_price") val referencePrice: Double? = null,
    /** Posted in a forum topic: the topic's id, and its title when known. */
    @SerialName("topic_id") val topicId: Long? = null,
    /** The forum group's own id, when [channelId] is one of its topics as a channel of its own. */
    @SerialName("parent_channel_id") val parentChannelId: Long? = null,
    val topic: String? = null,
) {
    /** The same channel message: an edit replaces what was shown for it. */
    val messageKey: String get() = "$channelId:$messageId"
}

@Serializable
data class HubSignalPage(val events: List<HubSignal> = emptyList(), @SerialName("latest_id") val latestId: Long = 0)

@Serializable
data class HubChannel(
    val id: Long,
    val name: String = "",
    @SerialName("default_symbol") val defaultSymbol: String = "",
    /** The channel's trade setup as the brand's desk runs it (take-profit plan, layers, offsets), without a mode. */
    val setup: JsonObject? = null,
    /** False: the brand turned trailing stops off for this channel; the phone's engine never trails its trades. */
    @SerialName("trailing_allowed") val trailingAllowed: Boolean = true,
    /** The channel's pinned post as sent; read through [pinned]. Kept raw so a bad value never fails the list. */
    @SerialName("pinned") val pinnedJson: JsonElement? = null,
) {
    /** The rules read from the channel's pinned post, or null (none, or an older hub). Shown only, never traded on. */
    val pinned: HubPinned? get() = HubPinned.from(pinnedJson)
}

/** One channel's calls followed on live prices (`GET /v1/channels/records`): an estimate of the channel, not of an account. */
@Serializable
data class HubChannelRecord(
    @SerialName("channel_id") val channelId: Long,
    val calls: Int = 0,
    val filled: Int = 0,
    val won: Int = 0,
    val lost: Int = 0,
    val lapsed: Int = 0,
    val open: Int = 0,
    @SerialName("win_rate") val winRate: Double? = null,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("average_r") val averageR: Double? = null,
    /** The deepest fall in R from a running high, calls in the order they were made; 0 from an older hub. */
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    /** The most losing calls in a row. */
    @SerialName("worst_losing_run") val worstLosingRun: Int = 0,
)

/** One timing summary from `GET /v1/platform/speed`. `who` is "all" or a phone. */
@Serializable
data class HubSpeed(
    val kind: String,
    val who: String,
    val count: Int = 0,
    @SerialName("p50_ms") val p50Ms: Long = 0,
    @SerialName("p95_ms") val p95Ms: Long = 0,
    @SerialName("max_ms") val maxMs: Long = 0,
)

/** A piece of the desk and whether it is up (`GET /v1/platform/status`, owners only). */
@Serializable
data class HubService(
    val service: String,
    val up: Boolean,
    val detail: String = "",
    @SerialName("seen_ms") val seenMs: Long? = null,
)

/** `GET /v1/push/config`. `webpush` is null when the hub has no push set up. */
@Serializable
data class HubPushConfig(val webpush: HubWebPush? = null, val apns: Boolean = false)

@Serializable
data class HubWebPush(
    @SerialName("vapid_public_key") val vapidPublicKey: String,
    @SerialName("allowed_origins") val allowedOrigins: List<String> = emptyList(),
)

// ---- admin ----------------------------------------------------------------

@Serializable
data class HubRole(
    val key: String,
    val name: String = "",
    val builtin: Boolean = false,
    val capabilities: List<String> = emptyList(),
    val users: Long = 0,
    @SerialName("editable_by_you") val editableByYou: Boolean = false,
)

@Serializable
data class HubGrant(@SerialName("channel_id") val channelId: Long, val allow: Boolean)

@Serializable
data class HubGrants(val grants: List<HubGrant> = emptyList(), @SerialName("entitled_channels") val entitledChannels: List<Long> = emptyList())

/** A channel the platform offers this brand, and how the brand hands it out. */
@Serializable
data class HubOffer(
    @SerialName("channel_id") val channelId: Long,
    val name: String = "",
    val label: String = "",
    /** Always "grant" now: only customers granted it receive it. */
    val access: String = "grant",
    @SerialName("default_symbol") val defaultSymbol: String = "",
    val live: Boolean = false,
    /** The brand's policy: false and members' phones do not trail stops on this channel's trades. */
    @SerialName("trailing_allowed") val trailingAllowed: Boolean = true,
)

@Serializable
data class HubAuditRow(
    val id: Long,
    @SerialName("tenant_id") val tenantId: String = "",
    @SerialName("at_ms") val atMs: Long = 0,
    val actor: Long? = null,
    val action: String = "",
    val target: String = "",
    val detail: JsonObject? = null,
)
