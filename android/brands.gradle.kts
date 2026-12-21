/**
 * The white-label brands, read once from design/tokens.json and checked.
 *
 * Applied by the root project. It publishes `rootProject.extra["brands"]` as a
 * list of plain maps, because a class declared in a script plugin cannot be
 * seen from other build scripts. `:shared` turns each brand into a flavour
 * with its BuildConfig fields, and `:app` into a flavour with its
 * application id suffix and signing.
 *
 * A brand missing a field the tokens' `brandSchema` requires, or its launcher
 * assets, fails the build here, with the brand and the field named, before
 * anything is compiled.
 */
val tokensFile = rootProject.file("../design/tokens.json")
val flavourSources = rootProject.file("shared/src")

@Suppress("UNCHECKED_CAST")
val tokens = groovy.json.JsonSlurper().parse(tokensFile) as Map<String, Any?>
@Suppress("UNCHECKED_CAST")
val schema = tokens["brandSchema"] as? Map<String, Any?> ?: error("$tokensFile has no brandSchema")
@Suppress("UNCHECKED_CAST")
val baseEntries = (tokens["brands"] as? List<Map<String, Any?>> ?: error("$tokensFile has no brands")).toMutableList()
// Optional self-contained private Brand Pack folder: pass -PbrandPackDir=brands-private
// or TALYON_BRAND_PACK_DIR to load `<dir>/brands.json` plus per-brand assets from
// `<dir>/<brandId>/res/` without modifying any tracked file in the public repo.
val brandPackDirRaw = (providers.gradleProperty("brandPackDir").orNull
    ?: System.getenv("TALYON_BRAND_PACK_DIR").orEmpty()).trim()
val brandPackDir: File? = brandPackDirRaw.takeIf { it.isNotEmpty() }?.let { raw ->
    File(raw).let { if (it.isAbsolute) it else rootProject.file("../$raw") }.also {
        require(it.isDirectory) { "Brand pack directory does not exist: $it" }
    }
}
val brandPackResById = mutableMapOf<String, File>()

// Optional Brand Pack overlay(s): pass -PbrandOverlay=path/to/brand.json[,...] or TALYON_BRAND_OVERLAY
// in CI/CD to inject private white-label brands without modifying the public repository.
val overlayPaths = buildList {
    brandPackDir?.let { dir ->
        val packJson = File(dir, "brands.json")
        require(packJson.isFile) { "Brand pack directory $dir is missing brands.json" }
        add(packJson.absolutePath)
    }
    (providers.gradleProperty("brandOverlay").orNull
        ?: System.getenv("TALYON_BRAND_OVERLAY").orEmpty())
        .split(',', File.pathSeparatorChar)
        .map { it.trim() }
        .filter { it.isNotEmpty() }
        .forEach { add(it) }
}
for (overlayPath in overlayPaths) {
    val f = File(overlayPath).let { if (it.isAbsolute) it else rootProject.file("../$overlayPath") }
    require(f.isFile) { "Brand overlay file does not exist: $f" }
    @Suppress("UNCHECKED_CAST")
    val parsed = groovy.json.JsonSlurper().parse(f)
    val overlayBrands: List<Map<String, Any?>> = when (parsed) {
        is List<*> -> parsed.filterIsInstance<Map<String, Any?>>()
        is Map<*, *> -> {
            val nested = parsed["brands"]
            if (nested is List<*>) nested.filterIsInstance<Map<String, Any?>>()
            else listOf(parsed as Map<String, Any?>)
        }
        else -> error("Unsupported brand overlay JSON in $f")
    }
    val overlaySetsDefault = overlayBrands.any { (it["android"] as? Map<*, *>)?.get("default") == true }
    if (overlaySetsDefault) {
        for (i in baseEntries.indices) {
            val entry = baseEntries[i].toMutableMap()
            val androidMap = (entry["android"] as? Map<*, *>)?.toMutableMap()
            if (androidMap != null && androidMap["default"] == true) {
                androidMap["default"] = false
                entry["android"] = androidMap
                baseEntries[i] = entry
            }
        }
    }
    for (ob in overlayBrands) {
        val obId = ob["id"] as? String
        if (obId != null) {
            val candidateRes = File(f.parentFile, "$obId/res")
            if (candidateRes.isDirectory) brandPackResById[obId] = candidateRes
        }
        val existingIdx = baseEntries.indexOfFirst { it["id"] == obId }
        if (existingIdx >= 0) baseEntries[existingIdx] = ob else baseEntries.add(ob)
    }
}
val entries: List<Map<String, Any?>> = baseEntries
fun Map<String, Any?>.at(path: String): Any? =
    path.split('.').fold(this as Any?) { node, key -> (node as? Map<*, *>)?.get(key) }

val problems = ArrayList<String>()
val colour = Regex("^#[0-9A-Fa-f]{6}$")
val brands: List<Map<String, Any?>> = entries.mapIndexed { index, e ->
    val id = e.at("id") as? String ?: "brands[$index]"
    for (path in schema["required"] as List<*>) if (e.at(path as String) == null) problems += "$id: missing $path"
    if (!Regex("^[a-z][a-zA-Z0-9]*$").matches(id)) problems += "$id: id must be a flavour name (lower camel case, letters and digits)"
    for (path in listOf("accent.dark", "accent.onDark", "accent.light", "accent.onLight")) {
        val v = e.at(path) as? String
        if (v != null && !colour.matches(v)) problems += "$id: $path is \"$v\", not #RRGGBB"
    }
    val suffix = e.at("android.applicationIdSuffix") as? String
    val explicitAppId = e.at("android.applicationId") as? String
    val effectiveAppId = explicitAppId ?: ("com.talyon.mobile" + (suffix ?: ""))
    (e.at("hubTenant") as? String)?.let { if (!Regex("^[a-z0-9]{2,40}$").matches(it)) problems += "$id: hubTenant must be 2-40 lowercase letters or digits" }
    if (suffix != null && !Regex("^\\.[a-z][a-z0-9_]*$").matches(suffix)) problems += "$id: android.applicationIdSuffix must look like \".client\""
    val resRoot = brandPackResById[id] ?: File(flavourSources, "$id/res")
    for (asset in schema["assets"] as List<*>) {
        // The launcher foreground may be a vector or, for a brand whose logo is artwork, PNGs per density.
        val png = asset == "drawable/ic_launcher_foreground.xml" && File(resRoot, "drawable-xxxhdpi/ic_launcher_foreground.png").isFile
        if (!png && !File(resRoot, "$asset").isFile) problems += "$id: missing asset $resRoot/$asset"
    }
    (e.at("assets.wordmark") as? String)?.let { wm ->
        val inPack = brandPackDir?.let { File(it, wm).isFile } == true
        if (!inPack && !rootProject.file("../$wm").isFile) problems += "$id: assets.wordmark $wm does not exist"
    }
    (e.at("android.signing") as? String)?.let { if (!rootProject.file(it).isFile) problems += "$id: android.signing android/$it does not exist" }
    fun hex(path: String) = "FF" + (e.at(path) as? String).orEmpty().removePrefix("#").uppercase()
    mapOf(
        "id" to id,
        "name" to (e.at("name") as? String ?: ""),
        "customerApp" to (e.at("customerApp") == true),
        "accent" to hex("accent.dark"),
        "onAccent" to hex("accent.onDark"),
        "accentLight" to hex("accent.light"),
        "onAccentLight" to hex("accent.onLight"),
        "colourBlindDefault" to (e.at("defaults.colourBlind") == true),
        "isDefault" to (e.at("android.default") == true),
        "applicationId" to effectiveAppId,
        "explicitApplicationId" to explicitAppId,
        "applicationIdSuffix" to suffix,
        "resDir" to brandPackResById[id],
        "terminalBridge" to (e.at("android.terminalBridge") == true),
        // Its own website; a brand without one shows no links to one.
        "website" to (e.at("website") as? String),
        "symbols" to (e.at("android.symbols") as? List<*>).orEmpty().map { it.toString() },
        "updateFeedUrl" to (e.at("android.updateFeedUrl") as? String),
        "signing" to (e.at("android.signing") as? String),
        // The id this brand's app was installed under before (com.golddesk.mobile): the new
        // app takes its settings over on first start (AppHandoff.kt).
        "legacyApplicationId" to (e.at("android.legacyApplicationId") as? String),
        // The brand's tenant id on talyon-hub (docs/HUB.md); the flavour id unless the tokens say otherwise.
        "hubTenant" to (e.at("hubTenant") as? String ?: id),
    )
}
if (brands.isEmpty()) problems += "no brands"
if (brands.count { it["isDefault"] == true } != 1) problems += "exactly one brand needs android.default = true (the owner's app)"
brands.groupBy { it["id"] }.filterValues { it.size > 1 }.keys.forEach { problems += "$it: id used twice" }
brands.groupBy { it["applicationId"] }.filterValues { it.size > 1 }.keys.forEach { problems += "applicationId $it used by more than one brand" }
require(problems.isEmpty()) { "design/tokens.json brands are incomplete:\n  " + problems.joinToString("\n  ") }

extra["brands"] = brands
