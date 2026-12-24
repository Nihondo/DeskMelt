package com.dmng.deskmelt.android

import org.junit.Assert.assertEquals
import org.junit.Test

class SystemInfoFormatTest {
    @Test
    fun formatsHeaderAndRowsAsPlainText() {
        val text = formatSystemInfoText(
            "DeskMelt 0.9.0 (Protocol 26)",
            listOf(
                "OS" to "Android 15 (API 35) · arm64-v8a",
                "HEVC Decode" to "Hardware (c2.qti.hevc.decoder)",
            ),
        )
        assertEquals(
            "DeskMelt 0.9.0 (Protocol 26)\nOS: Android 15 (API 35) · arm64-v8a\nHEVC Decode: Hardware (c2.qti.hevc.decoder)",
            text,
        )
    }
}
