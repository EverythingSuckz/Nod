package rocks.wrench.nod.ui

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.mlkit.vision.MlKitAnalyzer
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.toComposeRect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import kotlinx.coroutines.delay
import kotlin.math.min

private const val LOCK_SHOWN_MS = 450L

@Composable
fun QrCamera(onCode: (String) -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val report by rememberUpdatedState(onCode)
    val controller = remember { LifecycleCameraController(context) }
    var seen by remember { mutableStateOf<Rect?>(null) }
    var read by remember { mutableStateOf<String?>(null) }

    DisposableEffect(owner) {
        val scanner = BarcodeScanning.getClient(
            BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build(),
        )
        val main = ContextCompat.getMainExecutor(context)
        controller.cameraSelector = CameraSelector.DEFAULT_BACK_CAMERA
        controller.setEnabledUseCases(CameraController.IMAGE_ANALYSIS)
        // Asking for view coordinates is what lets the frame sit on the code in the preview.
        controller.setImageAnalysisAnalyzer(
            main,
            MlKitAnalyzer(listOf(scanner), ImageAnalysis.COORDINATE_SYSTEM_VIEW_REFERENCED, main) { result ->
                val code = result.getValue(scanner)?.firstOrNull { it.rawValue != null }
                seen = code?.boundingBox?.toComposeRect()
                if (read == null) read = code?.rawValue
            },
        )
        controller.bindToLifecycle(owner)
        onDispose {
            controller.clearImageAnalysisAnalyzer()
            controller.unbind()
            scanner.close()
        }
    }
    LaunchedEffect(read) {
        val text = read ?: return@LaunchedEffect
        delay(LOCK_SHOWN_MS)
        report(text)
    }

    Box(modifier) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = {
                PreviewView(it).apply {
                    // A texture, so the rounded corners of the sheet can clip it.
                    implementationMode = PreviewView.ImplementationMode.COMPATIBLE
                    scaleType = PreviewView.ScaleType.FILL_CENTER
                    this.controller = controller
                }
            },
        )
        Reticle(seen, locked = read != null)
    }
}

@Composable
private fun Reticle(target: Rect?, locked: Boolean) {
    val colour by animateColorAsState(if (locked) MaterialTheme.colorScheme.primary else Color.White, label = "frame")
    val breath by rememberInfiniteTransition(label = "frame").animateFloat(
        initialValue = 0.95f,
        targetValue = 1.05f,
        animationSpec = infiniteRepeatable(tween(1_100), RepeatMode.Reverse),
        label = "breath",
    )
    val snap = spring<Float>(Spring.DampingRatioMediumBouncy, Spring.StiffnessMediumLow)
    var last by remember { mutableStateOf(Rect.Zero) }
    if (target != null) last = target
    val left by animateFloatAsState(last.left, snap, label = "left")
    val top by animateFloatAsState(last.top, snap, label = "top")
    val right by animateFloatAsState(last.right, snap, label = "right")
    val bottom by animateFloatAsState(last.bottom, snap, label = "bottom")
    val found by animateFloatAsState(if (target == null) 0f else 1f, snap, label = "found")

    Canvas(Modifier.fillMaxSize()) {
        val side = min(size.width, size.height) * 0.6f * (1f + (breath - 1f) * (1f - found))
        val resting = Rect(center.x - side / 2, center.y - side / 2, center.x + side / 2, center.y + side / 2)
        val margin = 14.dp.toPx()
        val onCode = Rect(left - margin, top - margin, right + margin, bottom + margin)
        val frame = Rect(
            resting.left + (onCode.left - resting.left) * found,
            resting.top + (onCode.top - resting.top) * found,
            resting.right + (onCode.right - resting.right) * found,
            resting.bottom + (onCode.bottom - resting.bottom) * found,
        )
        val arm = min(frame.width, frame.height) * 0.24f
        val bend = min(18.dp.toPx(), arm / 2)
        val corners = Path()
        for ((x, dx) in listOf(frame.left to 1f, frame.right to -1f)) {
            for ((y, dy) in listOf(frame.top to 1f, frame.bottom to -1f)) {
                corners.moveTo(x, y + dy * arm)
                corners.lineTo(x, y + dy * bend)
                corners.quadraticTo(x, y, x + dx * bend, y)
                corners.lineTo(x + dx * arm, y)
            }
        }
        drawPath(corners, colour, style = Stroke(5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}
