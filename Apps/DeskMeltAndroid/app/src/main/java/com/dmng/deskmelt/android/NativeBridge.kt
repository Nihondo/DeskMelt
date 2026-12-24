package com.dmng.deskmelt.android

import android.view.Surface

/**
 * The one hand-written JNI call (`native_bridge.rs` in `dm-android`): a [Surface] becomes an `ANativeWindow` pointer that
 * is handed to `Session.attachWindow`, so that the Rust decoder draws on the surface and no frame crosses JNI.
 */
object NativeBridge {
    init {
        System.loadLibrary("dm_android")
    }

    /** An acquired `ANativeWindow*`, or 0. The caller must pass it to `Session.attachWindow`, which owns it from then on. */
    external fun windowFromSurface(surface: Surface): Long
}
