package com.dmng.deskmelt.android

import com.google.zxing.BarcodeFormat
import com.google.zxing.common.BitMatrix
import com.google.zxing.qrcode.QRCodeWriter
import java.nio.ByteBuffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrDecoderTest {
    private val link = "deskmelt://pair?host=my-mac.example.ts.net&port=47800&code=ABCD-EFGH-JKLM-NPQR&name=%E6%9B%B8%E6%96%8E"

    private fun code(size: Int): BitMatrix = QRCodeWriter().encode(link, BarcodeFormat.QR_CODE, size, size)

    /** A gray camera frame with the code at ([left], [top]); the bytes between the rows are noise, and the last row has none. */
    private fun frame(code: BitMatrix, width: Int, height: Int, rowStride: Int, left: Int, top: Int, turned: Boolean = false): ByteBuffer {
        val bytes = ByteArray(rowStride * (height - 1) + width) { if (it % rowStride < width) 120 else (it * 31).toByte() }
        for (y in 0 until code.height) for (x in 0 until code.width) {
            val isDark = if (turned) code.get(y, code.width - 1 - x) else code.get(x, y)
            bytes[(top + y) * rowStride + left + x] = if (isDark) 40 else 200.toByte()
        }
        return ByteBuffer.wrap(bytes)
    }

    @Test
    fun readsACodeInACameraFrameWithPaddedRows() {
        assertEquals(link, QrDecoder.textInLuminance(frame(code(300), 1280, 960, 1344, 700, 500), 1344, 1280, 960))
    }

    @Test
    fun readsACodeInAFrameWithoutPadding() {
        assertEquals(link, QrDecoder.textInLuminance(frame(code(300), 640, 480, 640, 20, 30), 640, 640, 480))
    }

    @Test
    fun readsATurnedCode() {
        assertEquals(link, QrDecoder.textInLuminance(frame(code(300), 1280, 960, 1280, 100, 100, turned = true), 1280, 1280, 960))
    }

    @Test
    fun readsACodeInAPicture() {
        val code = code(240)
        val pixels = IntArray(240 * 240) { if (code.get(it % 240, it / 240)) 0xFF000000.toInt() else 0xFFFFFFFF.toInt() }
        assertEquals(link, QrDecoder.textInPixels(pixels, 240, 240))
    }

    @Test
    fun findsNothingInAFrameWithoutASensibleSize() {
        val plane = ByteBuffer.wrap(ByteArray(640 * 480))
        assertNull(QrDecoder.textInLuminance(plane, 0, 0, 0))
        assertNull(QrDecoder.textInLuminance(plane, 320, 640, 480))
        assertNull(QrDecoder.textInLuminance(plane, 640, 640, 0))
    }

    @Test
    fun findsNothingInAnEmptyFrame() {
        assertNull(QrDecoder.textInLuminance(ByteBuffer.wrap(ByteArray(640 * 480) { 120 }), 640, 640, 480))
    }
}
