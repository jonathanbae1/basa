# JNA binds native symbols by name and reflects @Structure.FieldOrder and callbacks.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.* { *; }
# JNA's optional desktop AWT helpers are never loaded on Android.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window

# UniFFI generates JNA direct-mapping interfaces and Kotlin <-> Rust bridges.
-keep class uniffi.basa_ffi.** { *; }
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
-keepclassmembers class * implements uniffi.basa_ffi.VaultSubscriber { public *; }

# WorkManager's Room database is loaded by name and built through its generated no-arg constructor.
-keep class androidx.work.impl.WorkDatabase_Impl { public <init>(); }

# The speech engine's JNI symbols bind to this Kotlin file class and its native method names.
-keep class dev.basa.android.meetings.WhisperSpeechKt {
    native <methods>;
}
