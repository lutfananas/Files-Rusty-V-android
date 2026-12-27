import org.gradle.process.ExecOperations
import javax.inject.Inject

plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.serialization)
}

val ndk = "28.2.13676358"
val minApi = 30

android {
    namespace = "dev.nexus.engine"
    compileSdk = 36
    ndkVersion = ndk
    defaultConfig { minSdk = minApi }
}

kotlin { jvmToolchain(21) }

/** Builds the Rust workspace with plain cargo; no extra cargo plugin is needed. */
abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val targetDir: DirectoryProperty
    @get:Optional @get:Input abstract val linkerDir: Property<String>
    /** Rust target to Android ABI; an empty map builds for the host. */
    @get:Input abstract val targets: MapProperty<String, String>
    @get:Input abstract val api: Property<Int>
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun build() {
        val out = output.get().asFile
        if (targets.get().isEmpty()) {
            cargo(emptyList(), emptyMap())
            copy(targetDir.get().asFile.resolve("release/${System.mapLibraryName("nexus")}"), out)
        }
        targets.get().forEach { (target, abi) ->
            val env = target.uppercase().replace('-', '_')
            cargo(
                listOf("--target", target),
                mapOf("CARGO_TARGET_${env}_LINKER" to "${linkerDir.get()}/$target${api.get()}-clang"),
            )
            copy(targetDir.get().asFile.resolve("$target/release/libnexus.so"), out.resolve(abi))
        }
    }

    private fun cargo(args: List<String>, env: Map<String, String>) {
        // Android Studio on macOS does not inherit the shell PATH.
        val home = File(System.getProperty("user.home"), ".cargo/bin/cargo")
        exec.exec {
            workingDir = workspace.get().asFile
            environment(env)
            environment("CARGO_TARGET_DIR", targetDir.get().asFile.path)
            commandLine(listOf(if (home.exists()) home.path else "cargo", "build", "--release", "--locked", "-p", "nexus-jni") + args)
        }
    }

    private fun copy(from: File, dir: File) {
        dir.mkdirs()
        from.copyTo(dir.resolve(from.name), overwrite = true)
    }
}

val rust = rootProject.layout.projectDirectory.dir("rust")

fun TaskProvider<CargoBuild>.common() = apply {
    configure {
        workspace = rust
        targetDir = rust.dir("target")
        sources.from(rust.asFileTree.matching { exclude("target/**") })
        api = minApi
    }
}

val cargoAndroid = tasks.register<CargoBuild>("cargoAndroid") {
    targets = mapOf("aarch64-linux-android" to "arm64-v8a", "x86_64-linux-android" to "x86_64")
    // "darwin-x86_64" also serves Apple silicon: the binaries inside are universal.
    val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
    linkerDir = androidComponents.sdkComponents.ndkDirectory.map { it.dir("toolchains/llvm/prebuilt/$host/bin").asFile.path }
}.common()

/** Lets the JVM unit tests exercise the real engine instead of a fake. */
val cargoHost = tasks.register<CargoBuild>("cargoHost") {
    targets = emptyMap()
    output = layout.buildDirectory.dir("rust-host")
}.common()

androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoAndroid, CargoBuild::output)
}

tasks.withType<Test>().configureEach {
    dependsOn(cargoHost)
    val dir = layout.buildDirectory.dir("rust-host").get().asFile
    systemProperty("nexus.native.dir", dir.path)
}

dependencies {
    api(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.core)
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
