plugins {
    id("com.android.application") version "9.0.0" apply false
    id("com.android.library") version "9.0.0" apply false
    id("org.jetbrains.kotlin.android") version "2.2.0" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.0" apply false
    id("org.jetbrains.kotlin.plugin.serialization") version "2.2.0" apply false
}

// Two modules:
//   :shared  library: engine, JNI (gd-core), data, hub, the Compose screens and the brand flavours
//   :app     the native app: launcher, application id and signing
apply(from = "brands.gradle.kts")

val buildVersionCode = providers.gradleProperty("versionCode").orNull
    ?: System.getenv("ANDROID_VERSION_CODE") ?: "1"
val parsedVersionCode = buildVersionCode.toIntOrNull()
    ?: error("ANDROID_VERSION_CODE/versionCode must be an integer")
require(parsedVersionCode in 1..2100000000) { "Android versionCode is out of range" }
extra["appVersionCode"] = parsedVersionCode
extra["appVersionName"] = providers.gradleProperty("versionName").orNull ?: "1.0.$parsedVersionCode"

extra["buildToolsVersion"] = providers.gradleProperty("reactNativeBuildToolsVersion").orNull ?: "37.0.0"
extra["compileSdkVersion"] = providers.gradleProperty("reactNativeCompileSdk").orNull?.toInt() ?: 37
extra["minSdkVersion"] = 26
extra["targetSdkVersion"] = 35
extra["kotlinVersion"] = "2.2.0"
