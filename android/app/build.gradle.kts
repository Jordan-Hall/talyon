import java.util.Properties

/**
 * The native app: Kotlin and Compose only. Everything it runs is in :shared;
 * this module is the launcher, the application id and the signing.
 */
plugins {
    id("com.android.application")
    // For the Kotlin instrumented test in src/androidTest; the app's own code is in :shared.
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.serialization")
}

@Suppress("UNCHECKED_CAST")
val brands = rootProject.extra["brands"] as List<Map<String, Any?>>

android {
    // Not com.golddesk.mobile: that is :shared's namespace (its R and BuildConfig).
    namespace = "com.golddesk.mobile.nativeapp"
    compileSdk = providers.gradleProperty("reactNativeCompileSdk").orNull?.toInt() ?: 37
    buildToolsVersion = providers.gradleProperty("reactNativeBuildToolsVersion").orNull ?: "37.0.0"

    defaultConfig {
        // Base application id for open-source Talyon; brand flavours override via explicitApplicationId or suffix.
        applicationId = "com.talyon.mobile"
        minSdk = 26
        targetSdk = 35
        versionCode = rootProject.extra["appVersionCode"] as Int
        versionName = rootProject.extra["appVersionName"] as String
        // The order lifecycle test drives this app's screens, so it lives here.
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        if (project.hasProperty("arm64Only")) ndk { abiFilters += "arm64-v8a" }
    }

    flavorDimensions += "brand"
    productFlavors {
        for (b in brands) create(b["id"] as String) {
            dimension = "brand"
            isDefault = b["isDefault"] == true
            val appId = b["applicationId"] as String
            val explicitId = b["explicitApplicationId"] as String?
            // The bridge build (-PbridgeApplicationId): this brand under the id it used to have,
            // so an old install updates in place and then moves to the new id (AppHandoff.kt).
            val bridgeId = providers.gradleProperty("bridgeApplicationId").orNull?.takeIf { it.isNotBlank() }
            if (bridgeId != null) {
                applicationId = bridgeId
            } else if (explicitId != null) {
                applicationId = explicitId
            } else {
                (b["applicationIdSuffix"] as String?)?.let { applicationIdSuffix = it }
            }
            // shortcuts.xml cannot read the application id by itself: its capabilities must name this brand's package.
            resValue("string", "assistant_package", bridgeId ?: appId)
            // The other side of a move to a new id (AppHandoff.kt), for the manifest's <queries>; else itself.
            manifestPlaceholders["handoffPeer"] = if (bridgeId != null) appId else (b["legacyApplicationId"] as String?) ?: appId
            // Release signing: the brand's own properties file when the tokens
            // name one, else the shared keystore.properties. The debug build
            // type keeps the debug key, which takes precedence over a flavour's.
            val keystore = Properties().apply {
                rootProject.file(b["signing"] as String? ?: "keystore.properties").takeIf { it.exists() }
                    ?.inputStream()?.use { load(it) }
            }
            if (keystore.getProperty("storeFile") != null) {
                signingConfig = signingConfigs.create("${b["id"]}Release") {
                    storeFile = rootProject.file(keystore.getProperty("storeFile"))
                    storePassword = keystore.getProperty("storePassword")
                    keyAlias = keystore.getProperty("keyAlias")
                    keyPassword = keystore.getProperty("keyPassword")
                }
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), rootProject.file("shared/proguard-rules.pro"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    // For assistant_package (shortcuts.xml names the brand's package).
    buildFeatures { resValues = true }
}

dependencies {
    implementation(project(":shared"))
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test:core-ktx:1.6.1")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
    androidTestImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.7.3")
}

// The engine library comes from :shared's cargoNdk build. A copy left in this
// module's own jniLibs would win over it and ship an old engine (it did, 3 Oct).
tasks.matching { it.name == "preBuild" }.configureEach {
    doFirst {
        val stale = fileTree("src/main/jniLibs") { include("**/libtalyon_core.so", "**/libgd_core.so", "**/libmt5_*.so") }.files
        check(stale.isEmpty()) { "Old engine libraries in android/app/src/main/jniLibs would replace the fresh build: ${stale.joinToString()}" }
    }
}
