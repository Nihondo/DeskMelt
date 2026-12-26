package com.dmng.deskmelt.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CameraManager
import android.util.Size
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import uniffi.dm_android.PairingLinkInfo
import uniffi.dm_android.parsePairingLink
import java.util.concurrent.Executors

/**
 * The camera over the whole screen, reading a server's pairing QR code (A-36; the iPad's `QRScanSheet`). A code that is a
 * DeskMelt pairing link goes to [onLink], which connects at once as the iPad does (the user scanned it on purpose); any other
 * code says so and the camera goes on looking. Without the camera permission it says where to allow it.
 */
@Composable
fun QrScanScreen(onLink: (PairingLinkInfo) -> Unit, onCancel: () -> Unit) {
    val context = LocalContext.current
    BackHandler(onBack = onCancel)
    var isGranted by remember { mutableStateOf(context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    var isDenied by remember { mutableStateOf(false) }
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        isGranted = granted
        isDenied = !granted
    }
    LaunchedEffect(Unit) { if (!isGranted) request.launch(Manifest.permission.CAMERA) }
    var isUnknownCode by remember { mutableStateOf(false) }
    // The analyser reads frame after frame: once a pairing link has been passed on, the frames that follow (and the ones
    // already being read) must not connect again.
    var hasLinked by remember { mutableStateOf(false) }
    Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
        if (isGranted) CameraPreview(onText = { text ->
            if (hasLinked) return@CameraPreview
            val link = parsePairingLink(text)
            if (link != null) {
                hasLinked = true
                onLink(link)
            } else {
                isUnknownCode = true
            }
        })
        Column(
            modifier = Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(bottom = 24.dp, start = 16.dp, end = 16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (isDenied) Text(stringResource(R.string.camera_permission_denied), color = Color.White)
            if (isUnknownCode) {
                Text(
                    stringResource(R.string.not_a_deskmelt_qr),
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.background(MaterialTheme.colorScheme.surface.copy(alpha = 0.92f), BrandShapes.Medium).padding(10.dp),
                )
            }
            TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel), color = Color.White) }
        }
    }
}

/**
 * Whether the device has a camera to scan with. Asks the camera service, not `PackageManager`: the Retroid Pocket 4 Pro
 * declares `android.hardware.camera.any` (and more) but has no camera at all, and CameraX then fails to start.
 */
fun hasCamera(context: Context): Boolean = try {
    (context.getSystemService(Context.CAMERA_SERVICE) as CameraManager).cameraIdList.isNotEmpty()
} catch (error: Exception) {
    false
}

/** The back camera (the front one when there is no other), analysed for QR codes; every code read is passed on (the caller decides whether it is one of ours). */
@Composable
private fun CameraPreview(onText: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val analysisExecutor = remember { Executors.newSingleThreadExecutor() }
    val previewView = remember { PreviewView(context).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } }
    DisposableEffect(lifecycleOwner) {
        val providerFuture = ProcessCameraProvider.getInstance(context)
        var provider: ProcessCameraProvider? = null
        val mainExecutor = ContextCompat.getMainExecutor(context)
        // The provider can come after the screen is gone: the executor is closed by then.
        val isDisposed = java.util.concurrent.atomic.AtomicBoolean(false)
        providerFuture.addListener({
            if (isDisposed.get()) return@addListener
            // The provider fails when the device reports fewer cameras than it declares (or none): stay on the black
            // screen with Cancel instead of crashing.
            val bound = try {
                providerFuture.get().also { provider = it }
            } catch (error: Exception) {
                android.util.Log.w("DeskMelt", "qr: the camera could not be started: $error")
                return@addListener
            }
            val preview = Preview.Builder().build().also { it.surfaceProvider = previewView.surfaceProvider }
            // The default of 640x480 leaves too few pixels for a code that does not fill the picture.
            val resolution = ResolutionSelector.Builder()
                .setResolutionStrategy(ResolutionStrategy(Size(1280, 960), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                .build()
            val analysis = ImageAnalysis.Builder()
                .setResolutionSelector(resolution)
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            analysis.setAnalyzer(analysisExecutor) { proxy ->
                val text = proxy.use { frame ->
                    if (isDisposed.get()) return@use null
                    val brightness = frame.planes[0]
                    QrDecoder.textInLuminance(brightness.buffer, brightness.rowStride, frame.width, frame.height)
                } ?: return@setAnalyzer
                mainExecutor.execute { if (!isDisposed.get()) onText(text) }
            }
            try {
                bound.unbindAll()
                // A device with only a front camera (`hasCamera` counts any) scans with that one.
                val selector = if (bound.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                    CameraSelector.DEFAULT_BACK_CAMERA
                } else {
                    CameraSelector.DEFAULT_FRONT_CAMERA
                }
                bound.bindToLifecycle(lifecycleOwner, selector, preview, analysis)
            } catch (error: Exception) {
                android.util.Log.w("DeskMelt", "qr: the camera could not be started: $error")
            }
        }, mainExecutor)
        onDispose {
            isDisposed.set(true)
            provider?.unbindAll()
            analysisExecutor.shutdown()
        }
    }
    AndroidView(factory = { previewView }, modifier = Modifier.fillMaxSize())
}

/**
 * Debug builds only (`--es qrdecode FILE`, a picture in the app's files folder): reads the QR code in a picture with the same
 * scanner and the same parser as the camera and logs what it found (tag `DeskMelt`, lines that start with `qr decode:`), so
 * that an automated check can drive the reading without pointing a camera at a screen.
 */
fun decodeQrPicture(file: java.io.File) {
    val bitmap = android.graphics.BitmapFactory.decodeFile(file.path)
    if (bitmap == null) {
        android.util.Log.i("DeskMelt", "qr decode: ${file.name} is not a picture")
        return
    }
    val pixels = IntArray(bitmap.width * bitmap.height)
    bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
    val text = QrDecoder.textInPixels(pixels, bitmap.width, bitmap.height)
    val link = text?.let { parsePairingLink(it) }
    android.util.Log.i("DeskMelt", "qr decode: ${file.name} found=${text != null} link=${link?.let { "${it.host}:${it.port} name=${it.name}" }}")
}
