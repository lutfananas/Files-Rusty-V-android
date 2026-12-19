import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The Rust core (rustyfiles' rf-archive and rf-nearby through JNI), built for each ABI with cargo-ndk.
val rustDir: File = rootProject.file("rust")
val rustOut = layout.buildDirectory.dir("rust/out")
val rustJniLibs = layout.buildDirectory.dir("rust/jniLibs")
val abis = listOf("arm64-v8a", "armeabi-v7a", "x86_64")

android {
    namespace = "com.rustyfiles.android"
    // Android 17 (API 37), its second feature drop: the newest Jetpack libraries compile against it
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "com.rustyfiles.android"
        minSdk = 30
        targetSdk = 37
        versionCode = 6
        versionName = "1.3.0"
        ndk { abiFilters += abis }
    }

    // A release key from the environment (CI secrets) when there is one; otherwise the debug key, so the APK still installs.
    val keystore = System.getenv("RUSTY_KEYSTORE")?.let { file(it) }?.takeIf { it.exists() }
    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = keystore
                storePassword = System.getenv("RUSTY_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("RUSTY_KEY_ALIAS")
                keyPassword = System.getenv("RUSTY_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
            // the screenshot tests (Robolectric + Roborazzi) write their pictures to app/build/outputs/roborazzi
            all {
                it.systemProperty("roborazzi.test.record", "true")
                it.systemProperty("robolectric.dependency.repo.url", "https://repo1.maven.org/maven2")
            }
        }
    }

    packaging {
        // native libraries stay uncompressed and page-aligned in the APK (loaded straight from it)
        jniLibs.useLegacyPackaging = false
    }

    sourceSets["main"].jniLibs.directories.add(rustJniLibs.get().asFile.path)
}

val cargoNdk = tasks.register<Exec>("cargoNdk") {
    group = "rust"
    description = "Builds librf_android.so for every ABI with cargo-ndk"
    val ndkDir = androidComponents.sdkComponents.ndkDirectory
    val out = rustOut.get().asFile
    inputs.dir(File(rustDir, "src"))
    inputs.file(File(rustDir, "Cargo.toml"))
    inputs.file(File(rustDir, "Cargo.lock"))
    outputs.dir(out)
    workingDir = rustDir
    doFirst { environment("ANDROID_NDK_HOME", ndkDir.get().asFile.absolutePath) }
    val args = mutableListOf("cargo", "ndk")
    abis.forEach { args += listOf("-t", it) }
    args += listOf("-P", "30", "-o", out.absolutePath, "build", "--release", "--locked")
    commandLine(args)
}

// only our library: cargo-ndk also copies the cdylibs of dependencies, which nothing loads
val rustLibs = tasks.register<Sync>("rustLibs") {
    group = "rust"
    dependsOn(cargoNdk)
    from(rustOut) { include("**/librf_android.so") }
    into(rustJniLibs)
}

tasks.named("preBuild") { dependsOn(rustLibs) }

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.backdrop)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.icons)
    implementation(libs.compose.tooling.preview)
    debugImplementation(libs.compose.tooling)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.coil.compose)
    implementation(libs.coil.video)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui.compose)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    debugImplementation(libs.compose.ui.test.manifest)
}
