import org.gradle.process.ExecOperations
import javax.inject.Inject

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.nexus.gamebridge"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.nexus.gamebridge"
        minSdk = 33
        targetSdk = 36
        versionCode = 3
        versionName = "0.2.1"
    }

    // A debuggable app should not hold root. The debug key lets the APK install without further setup;
    // an APK built on another computer has another key, and installs only after removing the old one.
    buildTypes.getByName("release").signingConfig = signingConfigs.getByName("debug")

    // The recorder is a program, so it has to be a file on disk and not only an entry in the APK.
    packaging.jniLibs.useLegacyPackaging = true

    testOptions.unitTests.isReturnDefaultValues = true
}

kotlin { jvmToolchain(21) }

/** Builds the recorder with plain cargo, once for phones and once for the emulator. */
abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val crate: DirectoryProperty
    @get:Input abstract val linkers: Property<String>
    @get:Input abstract val api: Property<Int>
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun build() = mapOf("aarch64-linux-android" to "arm64-v8a", "x86_64-linux-android" to "x86_64").forEach { (target, abi) ->
        exec.exec {
            workingDir = crate.get().asFile
            environment("CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER", "${linkers.get()}/$target${api.get()}-clang")
            commandLine("cargo", "build", "--release", "--locked", "--target", target)
        }
        val to = output.get().dir(abi).asFile.apply { mkdirs() }
        crate.get().file("target/$target/release/bridge").asFile.copyTo(to.resolve("libbridge.so"), overwrite = true)
    }
}

val cargoBuild = tasks.register<CargoBuild>("cargoBuild") {
    crate = rootProject.layout.projectDirectory.dir("rust")
    sources.from(crate.asFileTree.matching { exclude("target/**") })
    api = 33
    // "darwin-x86_64" also serves Apple silicon.
    val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
    linkers = androidComponents.sdkComponents.ndkDirectory.map { it.dir("toolchains/llvm/prebuilt/$host/bin").asFile.path }
}

androidComponents.onVariants { it.sources.jniLibs?.addGeneratedSourceDirectory(cargoBuild, CargoBuild::output) }

dependencies { testImplementation("junit:junit:4.13.2") }
