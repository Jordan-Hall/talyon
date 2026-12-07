pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.PREFER_SETTINGS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "GoldDesk"
// Two modules: :shared (engine, JNI, data, hub, the Compose screens, brand
// flavours) and :app (the launcher, application id and signing). The React
// Native app was removed on 12 Nov 2026; it is in git history before then.
include(":shared", ":app")
