# UniFFI + JNA: JNA maps interface method names directly to native C symbols and reflects on Structure fields and Callbacks.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keep class uniffi.dm_android.** { *; }
-dontwarn com.sun.jna.**
-dontwarn java.awt.**
-dontwarn javax.swing.**

# ML Kit (A-36 QR scanning): its bundled firebase-components finds the registrars by name in the manifest and builds them
# with the no-argument constructor. The library's own rule keeps only the class, and R8 full mode (AGP 9's default) then
# drops the constructor: the scanner screen crashed in release (BarcodeRegistrar.<init>() missing, 2026-12-05).
-keep class * implements com.google.firebase.components.ComponentRegistrar { <init>(); }
