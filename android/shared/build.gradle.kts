import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.net.HttpURLConnection
import java.net.URI
import java.security.MessageDigest
import java.util.zip.ZipFile
import java.util.Properties

/**
 * Everything the app runs: the gd-core engine and its JNI library, the data
 * and hub clients, the Compose screens, and the brand flavours with their
 * BuildConfig fields. The app (:app) is this plus a launcher.
 */
plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

val sourceEpoch = System.getenv("SOURCE_DATE_EPOCH")?.let {
    it.toLongOrNull()?.takeIf { epoch -> epoch >= 0 }
        ?: error("SOURCE_DATE_EPOCH must be a non-negative integer")
} ?: (System.currentTimeMillis() / 1000)
val revision = (System.getenv("GD_BUILD_REVISION")?.takeIf { it.isNotBlank() }
    ?: System.getenv("GITHUB_SHA")).orEmpty().take(40)
val ndkRevision = providers.gradleProperty("nativeNdkVersion").orNull ?: "27.2.12479018"
val nativeOutput = layout.buildDirectory.dir("generated/jniLibs")
val tdlibJniPath = providers.gradleProperty("tdlibJniDir").orNull
if (project.hasProperty("requireNativeTelegram")) {
    require(!project.hasProperty("skipRust")) { "Native Telegram requires a native build" }
    require(!tdlibJniPath.isNullOrBlank()) { "Set -PtdlibJniDir to reviewed TDLib ABI libraries" }
    val abis = if (project.hasProperty("arm64Only")) listOf("arm64-v8a") else listOf("arm64-v8a", "x86_64")
    for (abi in abis) require(file("$tdlibJniPath/$abi/libtdjson.so").isFile) { "Missing TDLib library for $abi" }
}

/**
 * Refuse to build on the trading machine while the desk is armed.
 *
 * Proven on 22 Sep: cargo and gradle starve `terminal64` even at BelowNormal
 * priority, producing 20-31 second state publishes, stale snapshots that
 * reject entries outright, and timeouts on every stop modification. A build is
 * never worth a missed trade. `-PallowArmedBuild` overrides it when the risk
 * is understood and accepted.
 */
fun refuseIfDeskArmed() {
    if (project.hasProperty("allowArmedBuild")) return
    val env = rootProject.file("../harness.env").takeIf { it.exists() } ?: return
    var token = ""
    var ip = ""
    var port = "8791"
    env.readLines().forEach { line ->
        val m = Regex("""^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$""").find(line) ?: return@forEach
        when (m.groupValues[1]) {
            "CORE_TOKEN" -> token = m.groupValues[2].trim()
            "MOBILE_DESK_IP" -> ip = m.groupValues[2].trim()
            "MOBILE_CORE_PORT" -> port = m.groupValues[2].trim().ifBlank { "8791" }
        }
    }
    if (ip.isBlank() || token.isBlank()) return
    val armed = runCatching {
        val url = URI("http://$ip:$port/state").toURL()
        val c = url.openConnection() as HttpURLConnection
        c.connectTimeout = 1500
        c.readTimeout = 1500
        c.setRequestProperty("Authorization", "Bearer $token")
        c.inputStream.bufferedReader().use { it.readText() }.contains("\"armed\":true")
    }.getOrDefault(false)
    require(!armed) {
        "The desk is ARMED. Building here starves MetaTrader and costs trades " +
            "(20-31s state publishes, stale entries, stop-modify timeouts). " +
            "Build elsewhere, disarm first, or pass -PallowArmedBuild if you accept that."
    }
}
refuseIfDeskArmed()

fun quoted(v: String) = "\"" + v.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

/** Read by the root project from design/tokens.json and checked there (android/brands.gradle.kts). */
@Suppress("UNCHECKED_CAST")
val brands = rootProject.extra["brands"] as List<Map<String, Any?>>

// The hub every brand and every client uses when configured at build time.
// TALYON_HUB_URL / GD_HUB_URL (or MOBILE_HUB_URL in harness.env) points a build
// at a self-hosted talyon-hub instance; empty by default in open-source builds.
val defaultHubUrl = ""
val hubUrl: String = (System.getenv("TALYON_HUB_URL").orEmpty().ifBlank { System.getenv("GD_HUB_URL").orEmpty() }).ifBlank {
    rootProject.file("../harness.env").takeIf { it.exists() }?.readLines()
        ?.firstNotNullOfOrNull { Regex("""^\s*MOBILE_HUB_URL\s*=(.*)$""").find(it)?.groupValues?.get(1)?.trim()?.trim('"') }
        .orEmpty()
}.trimEnd('/').ifBlank { defaultHubUrl }

// Built-in Telegram client app credentials injected at release build time on OVH
// (never committed to git) so non-technical traders connect in 1 tap with zero API key setup.
val builtInTelegramApiId: Int = (providers.gradleProperty("telegramApiId").orNull
    ?: System.getenv("GD_TELEGRAM_API_ID").orEmpty()).trim().toIntOrNull() ?: 0
val builtInTelegramApiHash: String = (providers.gradleProperty("telegramApiHash").orNull
    ?: System.getenv("GD_TELEGRAM_API_HASH").orEmpty()).trim()

android {
    namespace = "com.golddesk.mobile"
    compileSdk = providers.gradleProperty("reactNativeCompileSdk").orNull?.toInt() ?: 37
    buildToolsVersion = providers.gradleProperty("reactNativeBuildToolsVersion").orNull ?: "37.0.0"
    ndkVersion = ndkRevision

    defaultConfig {
        minSdk = 26
        buildConfigField("int", "TELEGRAM_API_ID", builtInTelegramApiId.toString())
        buildConfigField("String", "TELEGRAM_API_HASH", quoted(builtInTelegramApiHash))
        // The same ABIs the Rust engine is built for (cargoNdk), for gdllm too.
        ndk { abiFilters += if (project.hasProperty("arm64Only")) listOf("arm64-v8a") else listOf("arm64-v8a", "x86_64") }
        // Release whatever the app variant: a Debug llama.cpp is unoptimised and was 55 MB (15 Nov).
        externalNativeBuild { cmake { arguments += listOf("-DANDROID_STL=c++_static", "-DCMAKE_BUILD_TYPE=Release") } }
        consumerProguardFiles("proguard-rules.pro")
    }

    // White label. One codebase, one engine, one set of screens. Each brand is
    // an entry in design/tokens.json plus its launcher assets in src/<id>/res/;
    // the flavours below are generated from those (see `brands`), so adding a
    // client is configuration and assets, never a code fork. The application
    // id suffix and release signing live with the app (:app).
    flavorDimensions += "brand"
    productFlavors {
        for (b in brands) create(b["id"] as String) {
            dimension = "brand"
            isDefault = b["isDefault"] == true
            buildConfigField("String", "BRAND_NAME", quoted(b["name"] as String))
            buildConfigField("String", "BRAND_WEBSITE", quoted((b["website"] as String?).orEmpty().trimEnd('/')))
            buildConfigField("String", "BRAND_ID", quoted(b["id"] as String))
            // The native app's id for this brand, as :app sets it. BrandTokensTest checks it.
            buildConfigField("String", "NATIVE_APPLICATION_ID", quoted(b["applicationId"] as String))
            // Moving an install to a new application id (AppHandoff.kt). The bridge build
            // (-PbridgeApplicationId, the old id) hands its settings to SUCCESSOR_APP_ID and
            // offers it as its update; the new app takes them from LEGACY_APP_ID.
            val bridge = providers.gradleProperty("bridgeApplicationId").orNull?.takeIf { it.isNotBlank() }
            buildConfigField("String", "SUCCESSOR_APP_ID", quoted(if (bridge != null) b["applicationId"] as String else ""))
            buildConfigField("String", "LEGACY_APP_ID", quoted(if (bridge != null) "" else (b["legacyApplicationId"] as String?).orEmpty()))
            // The brand's tenant on talyon-hub, sent with every sign-in.
            buildConfigField("String", "HUB_TENANT", quoted(b["hubTenant"] as String))
            // BrandTokensTest checks Theme.kt reads these as the tokens say.
            buildConfigField("String", "BRAND_ACCENT", quoted(b["accent"] as String))
            buildConfigField("String", "BRAND_ON_ACCENT", quoted(b["onAccent"] as String))
            buildConfigField("String", "BRAND_ACCENT_LIGHT", quoted(b["accentLight"] as String))
            buildConfigField("String", "BRAND_ON_ACCENT_LIGHT", quoted(b["onAccentLight"] as String))
            buildConfigField("boolean", "BRAND_CUSTOMER_APP", "${b["customerApp"]}")
            buildConfigField("boolean", "BRAND_COLOUR_BLIND_DEFAULT", "${b["colourBlindDefault"]}")
            buildConfigField("boolean", "SUPPORTS_TERMINAL_BRIDGE", "${b["terminalBridge"]}")
            // The markets the brand shows, whatever the broker calls them (see
            // BrandSymbols). Empty means every market.
            buildConfigField("String", "BRAND_SYMBOLS", quoted((b["symbols"] as List<*>).joinToString(",")))
            if (b["customerApp"] == true) {
                // Customer builds require explicit pairing and never inherit the owner desk.
                buildConfigField("String", "DESK_CORE_URL", quoted(""))
                buildConfigField("String", "DESK_BRIDGE_URL", quoted(""))
                buildConfigField("String", "DESK_NAME", quoted(""))
            }
            resValue("string", "app_name", b["name"] as String)
            // The brand's own feed when the tokens name one, else its feed on
            // the hub. Empty only for a build without a hub: then the desk the
            // app talks to serves updates.
            val feed = b["updateFeedUrl"] as String? ?: if (hubUrl.isNotBlank()) "$hubUrl/v1/app/${b["hubTenant"]}/latest.json" else ""
            buildConfigField("String", "UPDATE_FEED_URL", quoted(feed))
        }
    }

    buildTypes {
        // Debug builds alone may point the app at another hub or a desk by
        // address (About › Developer); a release build never shows either.
        debug { buildConfigField("boolean", "DEVELOPER_OPTIONS", "true") }
        release {
            isMinifyEnabled = false
            buildConfigField("boolean", "DEVELOPER_OPTIONS", "false")
        }
    }

    // gdllm: llama.cpp (CPU only) behind the on-device assistant (engine/LocalModel.kt). Built
    // only with -PwithLocalModel: the model is not offered (ModelConfig.OFFERED), and without
    // the library LocalModel reports itself unavailable.
    if (project.hasProperty("withLocalModel")) {
        externalNativeBuild { cmake { path = file("src/main/cpp/CMakeLists.txt"); version = "3.22.1" } }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures { compose = true; buildConfig = true; resValues = true }

    // A desk address is baked in only for an owner build that asks for it with
    // -PownerDeskPreset, and even then it is just the starting text of
    // "Connect a desk": prices and bars come from the engine on the phone.
    // Every other build, and every client brand, carries no desk address.
    // Credentials must be paired at runtime, never embedded as constants.
    val desk = Properties().apply {
        if (project.hasProperty("ownerDeskPreset")) rootProject.file("../harness.env").takeIf { it.exists() }?.readLines()?.forEach { line ->
            val m = Regex("""^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$""").find(line) ?: return@forEach
            if (m.groupValues[1] in setOf("MOBILE_DESK_IP", "MOBILE_DESK_NAME", "MOBILE_CORE_PORT", "MOBILE_BRIDGE_PORT")) {
                setProperty(m.groupValues[1], m.groupValues[2].trim())
            }
        }
    }
    val deskIp = desk.getProperty("MOBILE_DESK_IP").orEmpty()
    fun str(v: String) = "\"" + v.replace("\\", "\\\\").replace("\"", "\\\"") + "\""
    defaultConfig.buildConfigField("long", "BUILD_STAMP", "${sourceEpoch}L")
    defaultConfig.buildConfigField("String", "BUILD_REVISION", str(revision))
    defaultConfig.buildConfigField("String", "DESK_NAME", str(desk.getProperty("MOBILE_DESK_NAME").orEmpty().ifBlank { "Laptop" }))
    defaultConfig.buildConfigField("String", "DESK_CORE_URL", str(if (deskIp.isBlank()) "" else "http://$deskIp:${desk.getProperty("MOBILE_CORE_PORT").orEmpty().ifBlank { "8791" }}"))
    defaultConfig.buildConfigField("String", "DESK_CORE_TOKEN", str(""))
    defaultConfig.buildConfigField("String", "DESK_BRIDGE_URL", str(if (deskIp.isBlank()) "" else "http://$deskIp:${desk.getProperty("MOBILE_BRIDGE_PORT").orEmpty().ifBlank { "8702" }}"))
    defaultConfig.buildConfigField("String", "DESK_BRIDGE_TOKEN", str(""))
    defaultConfig.buildConfigField("String", "HUB_URL", str(hubUrl))
    // A library BuildConfig has no VERSION_NAME; both apps take theirs from the root project.
    defaultConfig.buildConfigField("String", "APP_VERSION_NAME", str(rootProject.extra["appVersionName"] as String))
    // The Android version code (the N of 1.0.N): what a feed's min_version_code is compared with.
    defaultConfig.buildConfigField("long", "APP_VERSION_CODE", "${rootProject.extra["appVersionCode"] as Int}L")
    testOptions { unitTests.isReturnDefaultValues = true }
}

// The talyon-core library cargoNdk builds, private brand-pack resources, and TDLib when given.
// Added through the variant API: AGP 9's library DSL refuses a typed lookup of its source sets.
val edgeModelsAssetsDir = layout.buildDirectory.dir("generated/edgeModelsAssets")
val stageEdgeAiModels = tasks.register<Sync>("stageEdgeAiModels") {
    group = "build"
    description = "Bundle verified Nexus v9.2, Nexus-MoE, Non-Decision AI, and TradeLM v9.2 models from web/public/models into Android assets/models"
    from(rootProject.file("../web/public/models"))
    into(edgeModelsAssetsDir.map { it.dir("models") })
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(stageEdgeAiModels) }

val brandResById = brands.mapNotNull { b -> (b["resDir"] as? File)?.let { (b["id"] as String) to it } }.toMap()
androidComponents {
    onVariants { variant ->
        val brandId = variant.flavorName
        if (brandId != null) {
            brandResById[brandId]?.let { variant.sources.res?.addStaticSourceDirectory(it.absolutePath) }
        }
        variant.sources.assets?.addStaticSourceDirectory(edgeModelsAssetsDir.get().asFile.absolutePath)
        variant.sources.jniLibs?.addStaticSourceDirectory(onnxDir.get().dir("jniLibs").asFile.absolutePath)
        if (!project.hasProperty("skipRust")) {
            variant.sources.jniLibs?.addStaticSourceDirectory(nativeOutput.get().asFile.absolutePath)
            tdlibJniPath?.let { variant.sources.jniLibs?.addStaticSourceDirectory(it) }
        }
        // The trade-review fixture, for the debug gallery's replay screen (UiGalleryActivity).
        if (variant.buildType == "debug") variant.sources.assets?.addStaticSourceDirectory(rootProject.file("../fixtures").absolutePath)
    }
}

val rustDir = rootProject.file("..")
val cargoNdk = tasks.register<Exec>("cargoNdk") {
    group = "build"
    description = "Cross-compile the locked talyon-core library for Android"
    workingDir = rustDir
    val out = nativeOutput.get().asFile.absolutePath
    val props = Properties().apply {
        rootProject.file("local.properties").takeIf { it.exists() }
            ?.inputStream()?.use { load(it) }
    }
    val sdkDir = props.getProperty("sdk.dir") ?: System.getenv("ANDROID_HOME") ?: ""
    val ndkDir = System.getenv("ANDROID_NDK_HOME")?.takeIf { it.isNotBlank() }
        ?: File(sdkDir, "ndk/$ndkRevision").absolutePath
    environment("ANDROID_NDK_HOME", ndkDir)
    environment("CARGO_NDK_PLATFORM", "26")
    if (sdkDir.isNotBlank()) environment("ANDROID_HOME", sdkDir)
    val args = mutableListOf("cargo", "ndk", "-t", "arm64-v8a")
    if (!project.hasProperty("arm64Only")) args.addAll(listOf("-t", "x86_64"))
    args.addAll(listOf("-o", out, "build", "--release", "--locked", "--lib", "-p", "talyon-core", "--features", "mt5-native-transport"))
    commandLine(args)
    onlyIf { !project.hasProperty("skipRust") }
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(cargoNdk) }
// The merge does not look inside the folder above, so a rebuilt core was left out and the last one packaged (27 Dec).
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach {
    inputs.files(fileTree(nativeOutput)).withPropertyName("nativeCore").withPathSensitivity(PathSensitivity.RELATIVE)
}
// Nor inside the models and fixtures: a model taken away stayed in the app.
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("Assets") || it.name.startsWith("package") && it.name.endsWith("Assets") }.configureEach {
    dependsOn(stageEdgeAiModels)
    inputs.files(fileTree(edgeModelsAssetsDir)).withPropertyName("edgeModels").withPathSensitivity(PathSensitivity.RELATIVE)
    inputs.files(fileTree(rootProject.file("../fixtures"))).withPropertyName("fixtures").withPathSensitivity(PathSensitivity.RELATIVE)
}

// On-device ONNX: one ONNX Runtime, shared by offline listening (sherpa-onnx, Moonshine) and the offline voice
// (tiny-voca, through ONNX Runtime's Java API). Both libraries are fetched once into build/onnx, checked against
// the SHA-256 below and unpacked, because a library module may not depend on a local .aar.
//  - sherpa-onnx 2.0.1 (Apache-2.0), the official shared-runtime AAR from github.com/k2-fsa/sherpa-onnx releases:
//    classes.jar, libsherpa-onnx-jni.so and the ONNX Runtime 1.28.2 it was built against (libonnxruntime.so).
//  - onnxruntime-android 1.28.0 (MIT) from Maven Central: only classes.jar and libonnxruntime4j_jni.so. Its own
//    libonnxruntime.so is left out. 1.28.2 is not on Maven Central; 1.28.0 and 1.28.2 share C API version 28 and the
//    Java layer asks for 23. ONNX Runtime tags its exported symbols with the release (OrtGetApiBase@VERS_1.28.0),
//    so the JNI library's version requirement is retagged to VERS_1.28.2: the name in .dynstr and its ELF hash in
//    .gnu.version_r, nothing else. The result is checked against its own SHA-256 per ABI.
// All libraries are 16 KB page aligned. Before this, sherpa's static-runtime AAR and onnxruntime-android 1.20.0
// shipped two runtimes, about 18 MB per ABI.
val sherpaVersion = "2.0.1"
val sherpaAarSha256 = "a8d09d1d32f3eb8520482c6d3d43fae674681c5b050385967c70a3c2c9bf0ee7"
val ortVersion = "1.28.0"
val ortAarSha256 = "f351a0638696f54b35184290dbc001d66daae17281ad0b548d2c70347d53b8a9"
val ortRuntimeVersion = "1.28.2"
val ortJniSha256 = mapOf(
    "arm64-v8a" to "784122ee634945519cadf68a1a84ed27110ea09900efc2eb1bc6b28bdc69a1c7",
    "x86_64" to "49e453467ad4074fb88a4a92f459933aa3491938ebac961b564fe8aa3ccec831",
)
val onnxDir = layout.buildDirectory.dir("onnx")
val onnxAbis = if (project.hasProperty("arm64Only")) listOf("arm64-v8a") else listOf("arm64-v8a", "x86_64")
val fetchOnnx = tasks.register("fetchOnnx") {
    val dir = onnxDir.get().asFile
    val abis = onnxAbis
    val sherpa = Triple(sherpaVersion, sherpaAarSha256, "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$sherpaVersion/sherpa-onnx-$sherpaVersion.aar")
    val ort = Triple(ortVersion, ortAarSha256, "https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime-android/$ortVersion/onnxruntime-android-$ortVersion.aar")
    val runtime = ortRuntimeVersion
    val jniSha = ortJniSha256
    inputs.property("sherpa", sherpa.toList())
    inputs.property("ort", ort.toList())
    inputs.property("jni", jniSha)
    inputs.property("abis", abis)
    outputs.dir(dir)
    doLast {
        fun sha(b: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }
        fun sha(f: File): String {
            val md = MessageDigest.getInstance("SHA-256")
            f.inputStream().use { input -> val buf = ByteArray(65536); while (true) { val n = input.read(buf); if (n < 0) break; md.update(buf, 0, n) } }
            return md.digest().joinToString("") { "%02x".format(it) }
        }
        fun fetch(name: String, url: String, expected: String): File {
            val aar = File(dir, name)
            if (aar.isFile && sha(aar) == expected) return aar
            val part = File(dir, "$name.part")
            (URI(url).toURL().openConnection() as HttpURLConnection).apply { connectTimeout = 30_000; readTimeout = 120_000; instanceFollowRedirects = true }
                .inputStream.use { input -> part.outputStream().use { input.copyTo(it) } }
            check(sha(part) == expected) { "$name does not match its SHA-256" }
            aar.delete()
            check(part.renameTo(aar)) { "could not save $name" }
            return aar
        }
        fun ZipFile.bytes(name: String): ByteArray =
            getInputStream(checkNotNull(getEntry(name)) { "$name is not in $this" }).use { it.readBytes() }
        fun put(path: String, bytes: ByteArray) = File(dir, path).apply { parentFile.mkdirs() }.writeBytes(bytes)
        // ELF symbol versioning: the SysV hash of a version name, as stored beside it in .gnu.version_r.
        fun elfHash(s: String): Int {
            var h = 0L
            for (c in s.toByteArray()) { h = ((h shl 4) + (c.toLong() and 0xff)) and 0xffffffffL; val g = h and 0xf0000000L; if (g != 0L) h = h xor (g ushr 24); h = h and g.inv() and 0xffffffffL }
            return h.toInt()
        }
        // Retags the one version requirement libonnxruntime4j_jni.so has on libonnxruntime.so (64-bit little-endian ELF).
        fun retag(elf: ByteArray, from: String, to: String): ByteArray {
            check(from.length == to.length)
            val b = ByteBuffer.wrap(elf).order(ByteOrder.LITTLE_ENDIAN)
            check(b.getInt(0) == 0x464c457f && elf[4] == 2.toByte() && elf[5] == 1.toByte()) { "not a 64-bit little-endian ELF" }
            fun cstr(at: Int): String { var e = at; while (elf[e] != 0.toByte()) e++; return String(elf, at, e - at) }
            val shoff = b.getLong(0x28).toInt(); val shentsize = b.getShort(0x3a).toInt(); val shnum = b.getShort(0x3c).toInt()
            fun sec(i: Int) = shoff + i * shentsize
            var changed = 0
            for (i in 0 until shnum) {
                if (b.getInt(sec(i) + 4) != 0x6ffffffe) continue // SHT_GNU_verneed
                val strtab = b.getLong(sec(b.getInt(sec(i) + 40)) + 24).toInt()
                var vn = b.getLong(sec(i) + 24).toInt()
                while (true) {
                    val file = cstr(strtab + b.getInt(vn + 4))
                    var aux = vn + b.getInt(vn + 8)
                    repeat(b.getShort(vn + 2).toInt()) {
                        val nameAt = strtab + b.getInt(aux + 8)
                        if (file == "libonnxruntime.so" && cstr(nameAt) == from) {
                            to.toByteArray().copyInto(elf, nameAt)
                            b.putInt(aux, elfHash(to))
                            changed++
                        }
                        aux += b.getInt(aux + 12)
                    }
                    val next = b.getInt(vn + 12); if (next == 0) break; vn += next
                }
            }
            check(changed == 1) { "expected one $from requirement on libonnxruntime.so, found $changed" }
            return elf
        }
        dir.mkdirs()
        File(dir, "jniLibs").deleteRecursively()
        ZipFile(fetch("sherpa-onnx-${sherpa.first}.aar", sherpa.third, sherpa.second)).use { zip ->
            put("sherpa-classes.jar", zip.bytes("classes.jar"))
            for (abi in abis) for (lib in listOf("libsherpa-onnx-jni.so", "libonnxruntime.so")) put("jniLibs/$abi/$lib", zip.bytes("jni/$abi/$lib"))
        }
        ZipFile(fetch("onnxruntime-android-${ort.first}.aar", ort.third, ort.second)).use { zip ->
            put("ort-classes.jar", zip.bytes("classes.jar"))
            for (abi in abis) {
                val jni = retag(zip.bytes("jni/$abi/libonnxruntime4j_jni.so"), "VERS_${ort.first}", "VERS_$runtime")
                check(sha(jni) == jniSha.getValue(abi)) { "the retagged $abi libonnxruntime4j_jni.so does not match its SHA-256" }
                put("jniLibs/$abi/libonnxruntime4j_jni.so", jni)
            }
        }
    }
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(fetchOnnx) }

dependencies {
    api(platform("androidx.compose:compose-bom:2024.09.03"))
    api("androidx.compose.ui:ui")
    api("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    api("androidx.activity:activity-compose:1.9.2")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.6")
    implementation("androidx.security:security-crypto:1.1.0-alpha06")
    implementation("androidx.biometric:biometric:1.1.0")
    // biometric pulls in fragment 1.2, whose FragmentActivity rejects the
    // request codes activity-compose generates: opening any document picker
    // (the native profile import) crashed MainActivity.
    api("androidx.fragment:fragment-ktx:1.8.3")
    api("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("com.google.zxing:core:3.5.3")
    // Offline voice (tiny-voca, ONNX Runtime's Java API) and offline listening (sherpa-onnx), unpacked by fetchOnnx above.
    implementation(files(onnxDir.get().file("ort-classes.jar"), onnxDir.get().file("sherpa-classes.jar")).builtBy(fetchOnnx))
    api("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
    implementation("androidx.work:work-runtime-ktx:2.9.1")
    // Delta updates (UpdatePatches.kt): zstd rebuilds the new APK from the installed one.
    // About 0.5 MB per ABI; its libraries are 16 KB page aligned. The JVM jar
    // below carries desktop natives so the unit tests can run a real patch.
    implementation("com.github.luben:zstd-jni:1.5.7-28@aar")
    implementation("androidx.glance:glance-appwidget:1.1.1")
    implementation("androidx.webkit:webkit:1.12.1")
    // UnifiedPush, the Google-free wake-up path to gd-hub (docs/HUB.md, Push).
    // 3.0.x matches this build's Kotlin 2.0. It depends on the JVM `tink`,
    // which duplicates security-crypto's `tink-android`, so it takes
    // tink-android instead, pinned to a version with the classes it needs.
    implementation("org.unifiedpush.android:connector:3.0.10") { exclude(group = "com.google.crypto.tink", module = "tink") }
    implementation("com.google.crypto.tink:tink-android:1.17.0")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.compose.ui:ui-tooling-preview")
    testImplementation("junit:junit:4.13.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
    testImplementation("com.github.luben:zstd-jni:1.5.7-28")
}
