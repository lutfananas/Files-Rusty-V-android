package dev.nexus.engine

import java.io.File

/** The only JNI entry point; see `rust/crates/nexus-jni`. */
internal object NativeBridge {
    init {
        // Set only by JVM tests, which run the host build of the same library.
        val hostDir = System.getProperty("nexus.native.dir")
        if (hostDir != null) System.load(File(hostDir, System.mapLibraryName("nexus")).path)
        else System.loadLibrary("nexus")
    }

    @JvmStatic
    external fun call(request: String): String
}
