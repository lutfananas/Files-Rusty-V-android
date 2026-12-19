# Called from Rust through JNI by name: keep the classes, their methods and RustyException's (int, String) constructor.
-keep class com.rustyfiles.android.core.** { *; }
-keep interface com.rustyfiles.android.core.** { *; }
-keepclassmembers class * implements com.rustyfiles.android.core.ProgressListener { *; }
-keepclassmembers class * implements com.rustyfiles.android.core.FerryListener { *; }
