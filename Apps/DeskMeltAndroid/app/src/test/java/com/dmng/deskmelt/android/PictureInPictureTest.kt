package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.dm_android.StageRect

/** The shape of the Picture in Picture window and the picture in it (A-79). */
class PictureInPictureTest {
    @Test
    fun theShapeIsTheWindows() {
        assertEquals(177 to 100, pictureInPictureShape(1920.0, 1080.0))
        assertEquals(100 to 200, pictureInPictureShape(400.0, 800.0))
        assertEquals(100 to 100, pictureInPictureShape(500.0, 500.0))
    }

    @Test
    fun aVeryLongWindowStaysWithinWhatAndroidAccepts() {
        for ((width, height) in listOf(4000.0 to 50.0, 50.0 to 4000.0, 2390.0 to 1000.0, 1000.0 to 2390.0, 2391.0 to 1000.0)) {
            val (x, y) = pictureInPictureShape(width, height)
            val shape = x.toDouble() / y
            assertTrue("$width x $height gave $x:$y", shape <= 2.39 && shape >= 1 / 2.39)
        }
    }

    @Test
    fun aWindowWithoutASizeHasAShapeToo() {
        assertEquals(16 to 9, pictureInPictureShape(0.0, 0.0))
        assertEquals(16 to 9, pictureInPictureShape(Double.NaN, 100.0))
    }

    @Test
    fun theWholePictureIsInTheMiddle() {
        assertEquals(StageRect(0, 50, 400, 200), wholePictureRect(1000.0, 500.0, 400, 300))
        assertEquals(StageRect(100, 0, 200, 300), wholePictureRect(200.0, 300.0, 400, 300))
        assertEquals(StageRect(0, 0, 400, 300), wholePictureRect(0.0, 0.0, 400, 300))
    }

    /** The review ba6c972..1a6a7df (agy R2). */
    @Test
    fun theStageIsTheUsersAgainOnlyWithTheApp() {
        val hold = StageHold()
        // An app that only stops and comes back holds nothing.
        assertFalse(hold.update(isAppStopped = true, isInPictureInPicture = false))
        assertFalse(hold.isHeld)
        assertFalse(hold.update(isAppStopped = false, isInPictureInPicture = false))
        // Made large again: the app is on screen.
        assertFalse(hold.update(isAppStopped = false, isInPictureInPicture = true))
        assertTrue(hold.isHeld)
        assertTrue(hold.update(isAppStopped = false, isInPictureInPicture = false))
        assertFalse(hold.isHeld)
        // Closed with its ×: the app stops first, and comes back later.
        hold.update(isAppStopped = false, isInPictureInPicture = true)
        assertFalse(hold.update(isAppStopped = true, isInPictureInPicture = true))
        assertFalse(hold.update(isAppStopped = true, isInPictureInPicture = false))
        assertTrue(hold.isHeld)
        assertTrue(hold.update(isAppStopped = false, isInPictureInPicture = false))
        // The screen went off and on during it.
        hold.update(isAppStopped = false, isInPictureInPicture = true)
        hold.update(isAppStopped = true, isInPictureInPicture = true)
        assertFalse(hold.update(isAppStopped = false, isInPictureInPicture = true))
        assertTrue(hold.isHeld)
    }

    @Test
    fun nothingIsWatchedOnceTheAppIsAwayOrItsPictureIsGone() {
        assertFalse(isNothingWatched(isAppStopped = false, isInPictureInPicture = false, hasStageWindow = false))
        assertFalse(isNothingWatched(isAppStopped = false, isInPictureInPicture = true, hasStageWindow = true))
        assertTrue(isNothingWatched(isAppStopped = false, isInPictureInPicture = true, hasStageWindow = false))
        assertTrue(isNothingWatched(isAppStopped = true, isInPictureInPicture = false, hasStageWindow = true))
        assertTrue(isNothingWatched(isAppStopped = true, isInPictureInPicture = true, hasStageWindow = true))
    }
}
