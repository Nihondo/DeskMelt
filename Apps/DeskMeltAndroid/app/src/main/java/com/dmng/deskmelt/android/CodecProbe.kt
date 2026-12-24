package com.dmng.deskmelt.android

import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.util.Log
import android.view.Surface

/**
 * A-35's measurement (debug builds only, `--es screen codecprobe`): how many video decoders of one type the device lets run
 * at once. The stage will need one decoder per picture on screen (a window and its dialogs), and the Retroid's MediaTek
 * decoder is already known to be fragile. For each decoder of H.264 and HEVC it reports what the codec says
 * (`maxSupportedInstances`), then tries it: decoders are created, configured onto an off-screen surface and started one
 * after the other until one fails or [LIMIT] is reached, and the count that worked is logged (tag `DeskMelt`, lines that
 * start with `codecprobe:`). Nothing is decoded: the number is the instances the codec accepts, not the throughput.
 */
object CodecProbe {
    private const val TAG = "DeskMelt"
    private const val LIMIT = 16
    private val SIZES = listOf(1280 to 720, 1920 to 1080)

    fun run() {
        val list = MediaCodecList(MediaCodecList.REGULAR_CODECS)
        for (mime in listOf(MediaFormat.MIMETYPE_VIDEO_AVC, MediaFormat.MIMETYPE_VIDEO_HEVC)) {
            val decoders = list.codecInfos.filter { info -> !info.isEncoder && info.supportedTypes.any { it.equals(mime, ignoreCase = true) } }
            for (info in decoders) {
                val capabilities = info.getCapabilitiesForType(mime)
                val video = capabilities.videoCapabilities ?: continue
                Log.i(TAG, "codecprobe: $mime ${info.name} hardware=${info.isHardwareAccelerated} software=${info.isSoftwareOnly} " +
                    "maxInstances=${capabilities.maxSupportedInstances} sizes=${video.supportedWidths}x${video.supportedHeights}")
                for ((width, height) in SIZES) {
                    if (!video.isSizeSupported(width, height)) continue
                    Log.i(TAG, "codecprobe: $mime ${info.name} ${width}x$height ${countStarted(info, mime, width, height)}")
                }
            }
        }
        Log.i(TAG, "codecprobe: done")
    }

    /** How many decoders of [info] start at once at this size, and what stopped the next one. */
    private fun countStarted(info: MediaCodecInfo, mime: String, width: Int, height: Int): String {
        val codecs = mutableListOf<MediaCodec>()
        val surfaces = mutableListOf<Pair<SurfaceTexture, Surface>>()
        val started = System.nanoTime()
        var failure = "limit $LIMIT reached"
        for (index in 1..LIMIT) {
            var codec: MediaCodec? = null
            try {
                codec = MediaCodec.createByCodecName(info.name)
                val texture = SurfaceTexture(0)
                val surface = Surface(texture)
                surfaces += texture to surface
                codec.configure(MediaFormat.createVideoFormat(mime, width, height), surface, null, 0)
                codec.start()
                codecs += codec
            } catch (error: Exception) {
                // The one that failed is not counted.
                codec?.let { runCatching { it.release() } }
                failure = "instance $index failed: ${error.javaClass.simpleName}: ${error.message}"
                break
            }
        }
        val result = "started=${codecs.size} in ${(System.nanoTime() - started) / 1_000_000} ms ($failure)"
        codecs.forEach { runCatching { it.stop() }; runCatching { it.release() } }
        surfaces.forEach { (texture, surface) -> surface.release(); texture.release() }
        return result
    }
}
