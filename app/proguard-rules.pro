# Called from Rust by name.
-keepclasseswithmembernames class dev.nexus.engine.NativeBridge { native <methods>; }
# Readable crash logs for a personal build.
-keepattributes SourceFile,LineNumberTable
