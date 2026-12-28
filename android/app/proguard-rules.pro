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
