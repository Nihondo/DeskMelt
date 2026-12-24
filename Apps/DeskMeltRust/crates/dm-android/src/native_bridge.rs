//! The one JNI entry point: Kotlin's `SurfaceView` surface becomes an `ANativeWindow` pointer, which the app then hands
//! to `Session::attach_window` (a plain `u64` through UniFFI). The reference acquired here belongs to the decoder.
//!
//! Kotlin side: `com.dmng.deskmelt.android.NativeBridge.windowFromSurface(Surface): Long`.

use std::ffi::c_void;

use ndk::native_window::NativeWindow;

/// Returns an acquired `ANativeWindow*` for `surface`, or 0 when it has none. Whoever receives the pointer must hand it
/// to `attach_window`, which takes the reference over.
///
/// # Safety
/// Called by the JVM with a valid `JNIEnv*` and a `android.view.Surface` object.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_dmng_deskmelt_android_NativeBridge_windowFromSurface(
    env: *mut c_void,
    _class: *mut c_void,
    surface: *mut c_void,
) -> i64 {
    // SAFETY: `env` and `surface` are what the JVM passed for this call.
    let Some(window) = (unsafe { NativeWindow::from_surface(env.cast(), surface.cast()) }) else { return 0 };
    let pointer = window.ptr().as_ptr() as usize as i64;
    // The reference moves to the caller's `attach_window`; do not release it here.
    std::mem::forget(window);
    pointer
}
