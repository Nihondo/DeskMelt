package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.dm_android.FeedbackPhase

class PointerFeedbackTest {
    @Test
    fun aNewTouchDrawsNothingUntilItsFillingRestarted() {
        // The last touch's filling ran to the end after the finger lifted; the next tap must not draw it for a frame.
        assertEquals(0f, progressToDraw(FeedbackPhase.PROGRESSING, fillTouch = 1, touches = 2, fill = 1f))
    }

    @Test
    fun theFillingOfTheCurrentTouchIsDrawn() {
        assertEquals(0.4f, progressToDraw(FeedbackPhase.PROGRESSING, fillTouch = 2, touches = 2, fill = 0.4f))
    }

    @Test
    fun noPhaseButRestingDrawsTheFilling() {
        for (phase in listOf(FeedbackPhase.IDLE, FeedbackPhase.ARMED, FeedbackPhase.DRAGGING)) {
            assertEquals(0f, progressToDraw(phase, fillTouch = 2, touches = 2, fill = 1f))
        }
    }
}
