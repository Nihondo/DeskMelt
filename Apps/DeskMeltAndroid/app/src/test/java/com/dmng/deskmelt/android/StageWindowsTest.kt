package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.dm_android.WindowSummary

/** The stage's window among the server's, by the ID it was opened with (the review 1230eaa..ba6c972, codex R2 / R3). */
class StageWindowsTest {
    private fun window(id: Int, stageId: Int, isOpen: Boolean, remoteId: Int = id) = WindowSummary(
        windowId = id.toUInt(), stageId = stageId.toUInt(), remoteId = remoteId.toUInt(), appName = "Test", title = "Window $id", isMinimized = false, appId = "test",
        isDisplay = false, isOpen = isOpen, thumbnailBytes = 0u, frameWidth = 640.0, frameHeight = 480.0, buttonX = null, buttonY = null,
        buttonBackground = null, closeBounds = null, parentWindowId = null, isListed = true,
    )

    @Test
    fun aTabDraggedOutLeavesTheStageItsWindow() {
        // Opened as 7, whose tab 12 took its place; 7 was dragged out and is a window of its own.
        val windows = listOf(window(7, 7, isOpen = false), window(12, 7, isOpen = true), window(20, 20, isOpen = true))
        assertEquals(12u, windows.onStage(7u)?.windowId)
        assertEquals(20u, windows.onStage(20u)?.windowId)
        assertTrue(windows.isOpenOnStage(7u))
        // "Close on Remote" in Headless Mode (the review ba6c972..1a6a7df, codex R1).
        assertEquals(12u, windows.remoteId(7u))
        assertNull(windows.remoteId(8u))
        assertNull(windows.remoteId(null))
    }

    @Test
    fun aTabsWindowIsClosedByItsOwnIdAlsoBeforeTheListHasTheOtherOne() {
        // The card keeps the ID it was opened with; 7 may be another window's once the server hears of it (the review 1a6a7df..bd4f175, codex R1).
        assertEquals(12u, listOf(window(7, 7, isOpen = true, remoteId = 12)).remoteId(7u))
    }

    @Test
    fun aWindowThatIsNotOpenIsTheOneOfTheList() {
        val windows = listOf(window(7, 7, isOpen = false))
        assertEquals(7u, windows.onStage(7u)?.windowId)
        assertFalse(windows.isOpenOnStage(7u))
        assertNull(windows.onStage(8u))
        assertNull(windows.onStage(null))
    }
}
