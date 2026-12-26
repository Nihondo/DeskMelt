# UniFFI + JNA: JNA maps interface method names directly to native C symbols and reflects on Structure fields and Callbacks.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keep class uniffi.dm_android.** { *; }
-dontwarn com.sun.jna.**
-dontwarn java.awt.**
-dontwarn javax.swing.**
