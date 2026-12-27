plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "dev.nexus.desktop"
    compileSdk = 36
    // The same NDK as :core:engine, which strips the native library.
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.nexus.desktop"
        minSdk = 30
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // Signed with the local debug key, so that the APK installs without further setup.
            // Use your own key before giving the app to anyone else.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    buildFeatures {
        aidl = true
        compose = true
        buildConfig = true
    }

    androidResources { generateLocaleConfig = true }

    packaging { resources.excludes += "/META-INF/{AL2.0,LGPL2.1}" }

    testOptions.unitTests {
        isIncludeAndroidResources = true
        all {
            // UI tests run the real Rust engine, built for this computer.
            it.dependsOn(":core:engine:cargoHost")
            it.systemProperty("nexus.native.dir", rootProject.file("core/engine/build/rust-host").path)
            it.systemProperty("robolectric.graphicsMode", "NATIVE")
            // Activities get a context with a display, as on a device.
            it.systemProperty("robolectric.createActivityContexts", "true")
            // Pictures of the screens end up in app/build/screenshots.
            it.systemProperty("roborazzi.test.record", "true")
            it.maxHeapSize = "3g"
        }
    }

    lint {
        warningsAsErrors = false
        abortOnError = true
    }
}

kotlin { jvmToolchain(21) }

dependencies {
    implementation(project(":core:engine"))
    implementation(project(":core:windowing"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.datastore)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization.json)

    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    debugImplementation(libs.compose.ui.test.manifest)
}
