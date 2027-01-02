package com.dmng.deskmelt.android

import uniffi.dm_android.WindowSummary

/**
 * The window the stage has under [id] (`WindowSummary.stageId`): the open one, also when its ID on the server is another now
 * because a native tab took its place and the window [id] is one of its own again. Else the window of the list with that ID.
 */
internal fun List<WindowSummary>.onStage(id: UInt?): WindowSummary? =
    firstOrNull { it.isOpen && it.stageId == id } ?: firstOrNull { it.windowId == id }

/**
 * The server's ID of the window the stage has under [id], to close it there (`WindowSummary.remoteId`): [id] itself may be
 * another window's by now (a native tab dragged out of this one). Null when there is no such window.
 */
internal fun List<WindowSummary>.remoteId(id: UInt?): UInt? = onStage(id)?.remoteId

/** The window the stage has under [id] is open here. */
internal fun List<WindowSummary>.isOpenOnStage(id: UInt): Boolean = any { it.isOpen && it.stageId == id }
