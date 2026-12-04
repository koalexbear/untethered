# Rust calls these by JNI name or through JNA's reflective field and callback lookup.
-keep class org.matrix.rustsdk.Android { *; }
-keep class org.rustls.platformverifier.** { *; }
-keep class com.sun.jna.** { *; }
-keep class org.matrix.rustcomponents.sdk.** { *; }
-keep class uniffi.** { *; }
# JNA also ships desktop-only window helpers; Android never calls these AWT overloads.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window
