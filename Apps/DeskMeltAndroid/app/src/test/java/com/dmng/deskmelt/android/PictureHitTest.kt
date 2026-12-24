package com.dmng.deskmelt.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PictureHitTest {
    // A window letterboxed on a 1000 x 600 stage: the picture is 800 wide, with 100 px bars to its left and right.
    private fun isInside(x: Float, y: Float) = isInsidePicture(x, y, left = 100, top = 0, width = 800, height = 600)

    @Test
    fun aPointOnThePictureIsInside() {
        assertTrue(isInside(500f, 300f))
        assertTrue(isInside(100f, 0f))
        assertTrue(isInside(900f, 600f))
    }

    @Test
    fun aPointOnTheBlackBarsIsOutside() {
        assertFalse(isInside(50f, 300f))
        assertFalse(isInside(950f, 300f))
        assertFalse(isInside(500f, -1f))
        assertFalse(isInside(500f, 601f))
    }
}
