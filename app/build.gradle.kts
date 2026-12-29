plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.nexus.gamebridge"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.nexus.gamebridge"
        minSdk = 33
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
    }

    // A debuggable app should not hold root. The debug key lets the APK install without further setup;
    // an APK built on another computer has another key, and installs only after removing the old one.
    buildTypes.getByName("release").signingConfig = signingConfigs.getByName("debug")

    testOptions.unitTests.isReturnDefaultValues = true
}

kotlin { jvmToolchain(21) }

dependencies { testImplementation("junit:junit:4.13.2") }
