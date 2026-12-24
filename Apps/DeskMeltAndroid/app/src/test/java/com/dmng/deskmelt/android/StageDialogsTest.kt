package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.dm_android.StageButton
import uniffi.dm_android.StageInput
import uniffi.dm_android.StageRect

class StageDialogsTest {
    // A 800 x 600 pt window shown at half size (400 x 300 px) with a 50 px margin on a 500 x 400 px stage.
    private val content = StageRect(left = 50, top = 50, width = 400, height = 300)

    private val dialogs = listOf(DialogPlacement(8u, StageRect(left = 150, top = 100, width = 200, height = 100)))

    private fun down(x: Double, y: Double) = StageInput.MouseDown(StageButton.LEFT, x, y, 1L, 0)

    @Test
    fun aTouchOverADialogGoesToItInItsOwnFractionsAndOutsideItGoesToTheParent() {
        val router = DialogRouter()
        // (0.5, 0.4) of the parent's picture (400 x 300 at 50, 50) is the pixel (250, 170): the dialog (150, 100, 200 x 100) holds
        // it at (0.5, 0.7) of itself.
        val (target, input) = router.route(down(0.5, 0.4), content, dialogs)
        assertEquals(8u, target)
        val inside = input as StageInput.MouseDown
        assertEquals(0.5, inside.x, 1e-9)
        assertEquals(0.7, inside.y, 1e-9)
        router.route(StageInput.MouseUp(StageButton.LEFT, 0.5, 0.4, 1L, 0), content, dialogs)
        // The top left corner of the picture is not over the dialog.
        val (outsideTarget, outsideInput) = router.route(down(0.0, 0.0), content, dialogs)
        assertNull(outsideTarget)
        assertEquals(0.0, (outsideInput as StageInput.MouseDown).x, 1e-9)
    }

    @Test
    fun aDragThatStartedInADialogStaysInItUntilTheFingerLifts() {
        val router = DialogRouter()
        router.route(down(0.5, 0.4), content, dialogs)
        // Far outside the dialog, clamped to its edge.
        val (target, input) = router.route(StageInput.MouseDrag(StageButton.LEFT, 1.0, 1.0, 0), content, dialogs)
        assertEquals(8u, target)
        assertEquals(1.0, (input as StageInput.MouseDrag).x, 1e-9)
        val (upTarget, _) = router.route(StageInput.MouseUp(StageButton.LEFT, 1.0, 1.0, 1L, 0), content, dialogs)
        assertEquals(8u, upTarget)
        // After the lift the next touch is decided again.
        assertNull(router.route(down(0.0, 0.0), content, dialogs).first)
    }

    @Test
    fun withoutDialogsEverythingGoesToTheParentUntouched() {
        val input = down(0.3, 0.3)
        assertEquals(null to input, DialogRouter().route(input, content, emptyList()))
    }
}
