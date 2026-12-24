package com.dmng.deskmelt.android

/**
 * A-48: the Esc key of a hardware keyboard must not leave the stage.
 *
 * HyperOS (REDMI Pad 2, Android 16) delivers Esc (scan code 1) as `KEYCODE_BACK`. DeskMelt sends the key to the remote window as
 * Escape, and consumes it, but the system also calls the window's `OnBackInvokedCallback` after the key is released: the stage's
 * `BackHandler` then left the stage, so the key worked on the remote machine and closed the stage on this device at the same
 * time (`docs/tests/android-escape-back-20261127/RESULT.md`). A Back from the navigation bar or the gesture has no key event
 * of a keyboard, so it is not affected.
 *
 * [note] is called with the Esc key's events; [isBackFromEscape] asks, when the stage's Back callback runs, whether it came from
 * that key (one Back per Esc: the answer is true once). Only the key-down counts: on the REDMI Pad 2 the Back callback runs
 * before the app sees the key's release, so a release that counted would make a new pending Back after the key's own one was
 * used up, and the user's real Back a moment later was then ignored (2026-12-06, `docs/tests/a48-redmi-recheck-20261206/`).
 */
class EscapeBackGuard(private val windowMillis: Long = 1000) {
    private var lastEscapeMillis: Long? = null

    /** Whether this key event is a hardware keyboard's Esc that the system turned into Back. */
    fun isEscapeAsBack(keyCode: Int, scanCode: Int, isFromHardwareKeyboard: Boolean): Boolean =
        isFromHardwareKeyboard && keyCode == KEYCODE_BACK && scanCode == SCAN_CODE_ESC

    /** An event of Esc at `nowMillis` (a monotonic clock): a key-down makes a pending Back, a release does nothing. */
    fun note(isDown: Boolean, nowMillis: Long) {
        if (isDown) lastEscapeMillis = nowMillis
    }

    /**
     * Whether the Back that arrives at `nowMillis` follows an Esc closely enough to be that key's Back. The Esc is used up by the
     * Back it explains, so the next Back (the user's own, even a moment later) is a real one.
     */
    fun isBackFromEscape(nowMillis: Long): Boolean {
        val last = lastEscapeMillis ?: return false
        val isFromEscape = nowMillis - last in 0..windowMillis
        if (isFromEscape) lastEscapeMillis = null
        return isFromEscape
    }

    private companion object {
        const val KEYCODE_BACK = 4              // android.view.KeyEvent.KEYCODE_BACK (a constant: this class is tested without Android)
        const val SCAN_CODE_ESC = 1             // KEY_ESC of the Linux input layer
    }
}
