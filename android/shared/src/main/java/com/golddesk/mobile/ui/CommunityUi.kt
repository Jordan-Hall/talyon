@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubWords
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// What the four member screens (journal, live calls, hubs and events,
// traders) share: the list layout, loading and error lines, signed-in images,
// links out, and the lock that marks something for members only.

/** Deep links into the app: a live-call reminder that was tapped. */
object AppLinks {
    val liveCall = MutableStateFlow<Long?>(null)
    /** An event notice that was tapped: its event. */
    val event = MutableStateFlow<Long?>(null)
    /** A tapped price alert: open the chart at this market. */
    val chartSymbol = MutableStateFlow<String?>(null)
    /** A notification's Close or Breakeven button: open the app's one confirmation for that trade. */
    internal val tradeAction = MutableStateFlow<com.golddesk.mobile.engine.TradeActionRequest?>(null)
    /** A tapped signal result: open Signals' history, where its decision trail is. */
    val signal = MutableStateFlow<String?>(null)
    /** A result's fix button: "engine" or "settings". */
    val screen = MutableStateFlow<String?>(null)
    /** A tapped strategy on the strategy watch widget: open Strategies at it. */
    val strategy = MutableStateFlow<String?>(null)
    /** Words from the phone's assistant: run through the app's own assistant sheet, which asks before any order. */
    val assistant = MutableStateFlow<String?>(null)
}

/** One scrolling page with the app's gutters. */
@Composable
internal fun CommunityPage(padding: PaddingValues, content: LazyListScope.() -> Unit) {
    LazyColumn(
        Modifier.fillMaxSize().padding(padding),
        contentPadding = PaddingValues(horizontal = Space.l, vertical = Space.m),
        verticalArrangement = Arrangement.spacedBy(Space.m),
        content = content,
    )
}

/** A screen title in the display face, with a line under it saying what the screen is. */
@Composable
internal fun PageHead(title: String, intro: String? = null) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Text(title, style = MaterialTheme.typography.headlineMedium)
        intro?.let { Hint(it) }
    }
}

/** "Loading the schedule…": names what is loading (DESIGN.md, Loading). */
@Composable
internal fun LoadingLine(what: String) = Hint("Loading $what…")

/** What failed, and one way to try again. */
@Composable
internal fun FailedLine(message: String, onRetry: (() -> Unit)? = null) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Text(message, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
        if (onRetry != null) OutlinedButton(onClick = onRetry, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
    }
}

/**
 * The usual three states of something loaded from the hub: the last good
 * value when there is one (with the error above it), else the error, else
 * a loading line.
 */
@Composable
internal fun <T> Loaded(value: T?, error: String?, what: String, onRetry: () -> Unit, content: @Composable (T) -> Unit) {
    if (error != null) FailedLine(error, onRetry)
    when {
        value != null -> content(value)
        error == null -> LoadingLine(what)
    }
}

/** The hub's error in the app's words. */
internal fun hubError(e: Throwable): String = when (e) {
    // The app's own checks (a picture too big, a number that is not one) are already sentences.
    is IllegalArgumentException, is IllegalStateException -> e.message ?: HubWords.error(e, BuildConfig.BRAND_NAME)
    else -> HubWords.error(e, BuildConfig.BRAND_NAME)
}

/** Run a hub call off the screen and report its failure; true when it went through. */
internal suspend fun attempt(onError: (String) -> Unit, block: suspend () -> Unit): Boolean = try {
    block(); true
} catch (e: CancellationException) {
    throw e
} catch (e: Exception) {
    onError(hubError(e)); false
}

/** Signed out of the brand, or no hub: say so, and where to sign in. */
@Composable
internal fun NeedsBrandSignIn(padding: PaddingValues, what: String, onSignIn: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(padding).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        Text(what, style = MaterialTheme.typography.headlineMedium)
        Hint("Sign in to your ${BuildConfig.BRAND_NAME} account and this fills in.")
        Button(onClick = onSignIn, modifier = Modifier.heightIn(min = MinTap)) { Text("Sign in to ${BuildConfig.BRAND_NAME}") }
    }
}

/** The section is off at this brand (the hub answered 404). */
@Composable
internal fun NotOffered(padding: PaddingValues, what: String) {
    Column(Modifier.fillMaxSize().padding(padding).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        Text(what, style = MaterialTheme.typography.headlineMedium)
        Hint("${BuildConfig.BRAND_NAME} has not opened this yet. It appears on Home when it does.")
    }
}

/** A lock and "Members only": never colour alone. */
@Composable
internal fun MembersOnly(modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
        Icon(Icons.Filled.Lock, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text("Members only", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A plain card for a list row or a group on a detail page. */
@Composable
internal fun Panel(modifier: Modifier = Modifier, onClick: (() -> Unit)? = null, label: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(Radius.card)
    val tap = if (onClick != null) Modifier.clickable(onClickLabel = label, role = Role.Button, onClick = onClick) else Modifier
    Surface(modifier.fillMaxWidth().clip(shape).then(tap), shape = shape, color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline)) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs), content = content)
    }
}

/** A row that leads somewhere: title, a muted line, and the accent chevron. */
@Composable
internal fun LinkRow(title: String, detail: String, onClick: () -> Unit, trailing: String? = null) {
    Panel(onClick = onClick, label = "Open $title") {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (detail.isNotBlank()) Hint(detail)
            }
            trailing?.let { Text(it, style = MaterialTheme.typography.titleSmall) }
            Text("›", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.primary)
        }
    }
}

/** A choice of up to four, as a full-width segmented switch; the chosen one is ticked as well as filled. */
@Composable
internal fun <T> Segmented(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit, modifier: Modifier = Modifier) {
    SingleChoiceSegmentedButtonRow(modifier.fillMaxWidth()) {
        options.forEachIndexed { i, (value, label) ->
            SegmentedButton(
                selected = value == selected,
                onClick = { onSelect(value) },
                shape = SegmentedButtonDefaults.itemShape(i, options.size),
                label = { Text(label, maxLines = 1) },
            )
        }
    }
}

/** An image the hub keeps behind the sign-in (a screenshot, an avatar), fetched with it. */
@Composable
internal fun HubImage(api: Community, url: String, description: String, modifier: Modifier = Modifier, crop: Boolean = true, version: Long = 0) {
    var image by remember(url, version) { mutableStateOf<ImageBitmap?>(null) }
    var failed by remember(url, version) { mutableStateOf(false) }
    LaunchedEffect(url, version) {
        try {
            val bytes = api.image(url)
            image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            failed = image == null
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        }
    }
    Box(modifier.background(Elevation.surfaceHigh), contentAlignment = Alignment.Center) {
        val img = image
        when {
            img != null -> Image(img, description, Modifier.fillMaxSize(), contentScale = if (crop) ContentScale.Crop else ContentScale.Fit)
            failed -> Text("Image not available", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else -> Text("Loading…", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** A trader's picture, or their initials in the display face. */
@Composable
internal fun Avatar(api: Community, name: String, url: String?, size: Dp, version: Long = 0) {
    if (url != null) {
        HubImage(api, url, "$name's picture", Modifier.size(size).clip(CircleShape), version = version)
    } else {
        Box(Modifier.size(size).clip(CircleShape).background(Elevation.surfaceHigh), contentAlignment = Alignment.Center) {
            Text(initialsOf(name), style = DisplayType.section)
        }
    }
}

internal fun initialsOf(name: String): String =
    name.split(' ').filter { it.isNotBlank() }.take(2).joinToString("") { it.first().uppercase() }.ifEmpty { "?" }

/** Open a link (a call's join link, a path item) in the phone's browser or the app that handles it. */
internal fun openLink(context: Context, url: String): Boolean = runCatching {
    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}.isSuccess

/** Read a picked image: its bytes and type, refused above [maxBytes] with a sentence. */
internal fun readImage(context: Context, uri: Uri, maxBytes: Int): Pair<ByteArray, String> {
    val type = context.contentResolver.getType(uri) ?: "image/jpeg"
    require(type in setOf("image/png", "image/jpeg", "image/webp")) { "Pick a PNG, JPEG or WebP picture" }
    val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: error("Cannot open this picture")
    require(bytes.size <= maxBytes) { "The picture must be ${maxBytes / 1024} KB or less" }
    return bytes to type
}

/**
 * Read a picked screenshot, turn it upright, shrink its long edge to 1600 px and
 * re-encode it as JPEG 85, so it is small enough for the hub's 2 MB limit.
 */
internal fun readScreenshot(context: Context, uri: Uri): ByteArray {
    val type = context.contentResolver.getType(uri)
    require(type == null || com.golddesk.mobile.hub.ScreenshotScale.isAllowedMime(type)) { "Pick a PNG, JPEG or WebP picture" }
    val resolver = context.contentResolver
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) } ?: error("Cannot open this picture")
    require(bounds.outWidth > 0 && bounds.outHeight > 0) { "Pick a PNG, JPEG or WebP picture" }
    val opts = BitmapFactory.Options().apply { inSampleSize = com.golddesk.mobile.hub.ScreenshotScale.sampleSize(bounds.outWidth, bounds.outHeight) }
    val decoded = resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, opts) } ?: error("Cannot open this picture")
    val turn = runCatching {
        resolver.openInputStream(uri)?.use { s ->
            when (android.media.ExifInterface(s).getAttributeInt(android.media.ExifInterface.TAG_ORIENTATION, 1)) {
                android.media.ExifInterface.ORIENTATION_ROTATE_90 -> 90f
                android.media.ExifInterface.ORIENTATION_ROTATE_180 -> 180f
                android.media.ExifInterface.ORIENTATION_ROTATE_270 -> 270f
                else -> 0f
            }
        } ?: 0f
    }.getOrDefault(0f)
    val (w, h) = com.golddesk.mobile.hub.ScreenshotScale.fit(decoded.width, decoded.height)
    val matrix = android.graphics.Matrix().apply {
        postScale(w.toFloat() / decoded.width, h.toFloat() / decoded.height)
        if (turn != 0f) postRotate(turn)
    }
    val out = android.graphics.Bitmap.createBitmap(decoded, 0, 0, decoded.width, decoded.height, matrix, true)
    val white = android.graphics.Bitmap.createBitmap(out.width, out.height, android.graphics.Bitmap.Config.ARGB_8888)
    android.graphics.Canvas(white).apply { drawColor(android.graphics.Color.WHITE); drawBitmap(out, 0f, 0f, null) }
    val bytes = java.io.ByteArrayOutputStream()
    white.compress(android.graphics.Bitmap.CompressFormat.JPEG, com.golddesk.mobile.hub.ScreenshotScale.JPEG_QUALITY, bytes)
    return bytes.toByteArray()
}

private val DAY_TIME =SimpleDateFormat("EEE d MMM, HH:mm", Locale.UK)
private val DAY_ONLY = SimpleDateFormat("d MMM yyyy", Locale.UK)

internal fun dayTime(ms: Long): String = synchronized(DAY_TIME) { DAY_TIME.format(Date(ms)) }
internal fun dayOnly(ms: Long): String = synchronized(DAY_ONLY) { DAY_ONLY.format(Date(ms)) }

/** The phone's offset from UTC now, in minutes east, for the journal's day buckets. */
internal fun localTzMinutes(): Int = CommunityWords.tzMinutes(java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()))

/** A community screen's hub, or the sign-in prompt. */
@Composable
internal fun WithHub(hub: HubSession?, padding: PaddingValues, what: String, onSignIn: () -> Unit, content: @Composable (HubSession, Community) -> Unit) {
    val signedIn = hub?.auth?.state?.collectAsState()?.value is com.golddesk.mobile.hub.HubAuthState.SignedIn
    if (hub == null || !signedIn) {
        NeedsBrandSignIn(padding, what, onSignIn)
        return
    }
    val api = remember(hub) { Community(hub.client) }
    content(hub, api)
}
