# Called from Rust by name.
-keepclasseswithmembernames class dev.nexus.engine.NativeBridge { native <methods>; }
# Readable crash logs for a personal build.
-keepattributes SourceFile,LineNumberTable
# Started by name with app_process.
-keep class dev.nexus.desktop.host.WindowHostMain { public static void main(java.lang.String[]); }
