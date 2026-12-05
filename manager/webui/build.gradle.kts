@file:Suppress("UnstableApiUsage")

plugins {
    alias(libs.plugins.agp.lib)
}

val rootExtra = rootProject.extra.properties
val webuiCompileSdkVersion = (rootExtra["androidCompileSdkVersion"] as? Int) ?: 37
val webuiCompileSdkVersionMinor = (rootExtra["androidCompileSdkVersionMinor"] as? Int) ?: 0
val webuiBuildToolsVersion = (rootExtra["androidBuildToolsVersion"] as? String) ?: "37.0.0"
val webuiMinSdkVersion = (rootExtra["androidMinSdkVersion"] as? Int) ?: 31
val webuiSourceCompatibility = (rootExtra["androidSourceCompatibility"] as? JavaVersion) ?: JavaVersion.VERSION_21
val webuiTargetCompatibility = (rootExtra["androidTargetCompatibility"] as? JavaVersion) ?: JavaVersion.VERSION_21

android {
    namespace = "me.weishu.kernelsu.webui"

    compileSdk {
        version =
            release(webuiCompileSdkVersion) {
                minorApiLevel = webuiCompileSdkVersionMinor
            }
    }
    buildToolsVersion = webuiBuildToolsVersion

    defaultConfig {
        minSdk = webuiMinSdkVersion
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = webuiSourceCompatibility
        targetCompatibility = webuiTargetCompatibility
    }

    lint {
        abortOnError = true
        checkReleaseBuilds = false
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    api(libs.com.github.topjohnwu.libsu.core)
    implementation(libs.com.github.topjohnwu.libsu.io)
    implementation(libs.androidx.webkit)
    implementation(libs.androidx.core.ktx)
    api(libs.kotlinx.coroutines.core)

    testImplementation(libs.junit)
}
