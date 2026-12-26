package com.dmng.deskmelt.android

import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.nio.ByteBuffer

/** Reads the QR code in a picture with ZXing (A-72). The picture may be turned any way: a QR code has no upright. */
object QrDecoder {
    private val hints = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.CHARACTER_SET to "UTF-8")

    /** The text in a camera frame's brightness plane, whose rows are [rowStride] bytes apart; null without a readable code. */
    fun textInLuminance(plane: ByteBuffer, rowStride: Int, width: Int, height: Int): String? {
        // The last row may end at its last pixel instead of filling the stride.
        val bytes = ByteArray(rowStride * height)
        plane.duplicate().apply { rewind() }.let { it.get(bytes, 0, minOf(it.remaining(), bytes.size)) }
        return text(PlanarYUVLuminanceSource(bytes, rowStride, height, 0, 0, width, height, false))
    }

    /** The text in a picture of ARGB pixels; null without a readable code. */
    fun textInPixels(pixels: IntArray, width: Int, height: Int): String? = text(RGBLuminanceSource(width, height, pixels))

    private fun text(source: LuminanceSource): String? = try {
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source)), hints).text
    } catch (error: ReaderException) {
        null
    }
}
