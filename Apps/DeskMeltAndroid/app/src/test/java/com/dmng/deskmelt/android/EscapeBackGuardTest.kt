package com.dmng.deskmelt.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EscapeBackGuardTest {
    @Test
    fun aBackAfterTheEscKeyOfAHardwareKeyboardIsTheKeysBack() {
        val guard = EscapeBackGuard()
        assertTrue(guard.isEscapeAsBack(keyCode = 4, scanCode = 1, isFromHardwareKeyboard = true))
        guard.note(isDown = true, nowMillis = 10_000)
        assertTrue(guard.isBackFromEscape(nowMillis = 10_150))      // the callback comes about 15 ms after the key's release
    }

    @Test
    fun theEscIsUsedUpByItsBackSoTheNextBackIsReal() {
        val guard = EscapeBackGuard()
        guard.note(isDown = true, nowMillis = 10_000)
        assertTrue(guard.isBackFromEscape(nowMillis = 10_015))       // the Back the key caused
        assertFalse(guard.isBackFromEscape(nowMillis = 10_500))      // the user's own Back right after
        guard.note(isDown = true, nowMillis = 20_000)                // a new Esc is a new pending Back
        assertTrue(guard.isBackFromEscape(nowMillis = 20_015))
    }

    @Test
    fun theReleaseAfterTheKeysBackDoesNotHideTheNextBack() {
        // REDMI Pad 2: down, then the Back callback, then the app sees the release; the user's Back 600 ms later is real.
        val guard = EscapeBackGuard()
        guard.note(isDown = true, nowMillis = 10_000)
        assertTrue(guard.isBackFromEscape(nowMillis = 10_128))
        guard.note(isDown = false, nowMillis = 10_128)
        assertFalse(guard.isBackFromEscape(nowMillis = 10_765))
    }

    @Test
    fun aBackLongAfterTheKeyOrWithoutAnyKeyIsARealBack() {
        val guard = EscapeBackGuard()
        assertFalse(guard.isBackFromEscape(nowMillis = 5_000))       // no Esc yet
        guard.note(isDown = true, nowMillis = 10_000)
        assertFalse(guard.isBackFromEscape(nowMillis = 11_001))      // the navigation bar's Back, a second later
        assertFalse(guard.isBackFromEscape(nowMillis = 9_999))       // never from before the key
    }

    @Test
    fun onlyTheEscKeyOfAHardwareKeyboardCounts() {
        val guard = EscapeBackGuard()
        assertFalse(guard.isEscapeAsBack(keyCode = 4, scanCode = 1, isFromHardwareKeyboard = false))   // a soft keyboard or a button
        assertFalse(guard.isEscapeAsBack(keyCode = 4, scanCode = 158, isFromHardwareKeyboard = true))  // the Back key (KEY_BACK)
        assertFalse(guard.isEscapeAsBack(keyCode = 111, scanCode = 1, isFromHardwareKeyboard = true))  // already KEYCODE_ESCAPE: nothing to ignore
    }

    @Test
    fun theWindowCanBeShorter() {
        val guard = EscapeBackGuard(windowMillis = 200)
        guard.note(isDown = true, nowMillis = 1_000)
        assertTrue(guard.isBackFromEscape(nowMillis = 1_200))
        guard.note(isDown = true, nowMillis = 2_000)
        assertFalse(guard.isBackFromEscape(nowMillis = 2_201))
    }
}
