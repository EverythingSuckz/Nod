package rocks.wrench.nod.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin

private const val TURN = 2f * PI.toFloat()
private const val RIPPLES = 12f
private const val HURRY = 0.2f

@Composable
fun wavePhase(millis: Int): State<Float> =
    rememberInfiniteTransition(label = "wave").animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(millis, easing = LinearEasing)),
        label = "phase",
    )

@Composable
fun DrainingRing(remaining: Float, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val colours = MaterialTheme.colorScheme
    val colour by animateColorAsState(if (remaining > HURRY) colours.primary else colours.error, label = "colour")
    val shown by animateFloatAsState(remaining.coerceIn(0f, 1f), tween(300, easing = LinearEasing), label = "left")
    val phase = wavePhase(2_400)
    Box(modifier, contentAlignment = Alignment.Center) {
        Canvas(Modifier.matchParentSize()) {
            val stroke = 4.dp.toPx()
            val amplitude = 1.5.dp.toPx()
            val middle = (size.minDimension - stroke) / 2 - amplitude
            val gap = (stroke * 2) / middle
            val end = TURN * shown
            val moved = phase.value
            fun point(angle: Float): Offset {
                val radius = middle + amplitude * sin(RIPPLES * angle - TURN * moved)
                return Offset(center.x + radius * sin(angle), center.y - radius * cos(angle))
            }

            val from = if (shown > 0f) end + gap else 0f
            val to = if (shown > 0f) TURN - gap else TURN
            if (from < to) {
                drawArc(
                    color = colours.outlineVariant,
                    startAngle = from * 360f / TURN - 90f,
                    sweepAngle = (to - from) * 360f / TURN,
                    useCenter = false,
                    topLeft = Offset(center.x - middle, center.y - middle),
                    size = Size(middle * 2, middle * 2),
                    style = Stroke(stroke, cap = StrokeCap.Round),
                )
            }
            if (shown > 0f) {
                val wave = Path()
                var angle = 0f
                wave.moveTo(point(0f).x, point(0f).y)
                while (angle < end) {
                    angle = min(angle + 0.03f, end)
                    wave.lineTo(point(angle).x, point(angle).y)
                }
                drawPath(wave, colour, style = Stroke(stroke, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
        content()
    }
}

fun Modifier.liquid(level: () -> Float, phase: State<Float>, colour: Color): Modifier = drawBehind {
    val level = level()
    if (level <= 0f) return@drawBehind
    val phase = phase.value
    val amplitude = 5.dp.toPx()
    val length = size.width / 1.4f
    // A full card stays full: the ripples sit above its top edge.
    val top = (size.height + 2 * amplitude) * (1f - level) - amplitude
    for ((direction, alpha) in listOf(-1f to 0.45f, 1f to 1f)) {
        val wave = Path()
        wave.moveTo(0f, size.height)
        var x = 0f
        while (x <= size.width) {
            wave.lineTo(x, top + amplitude * sin(TURN * (x / length + direction * phase + alpha)))
            x += 4f
        }
        wave.lineTo(size.width, top + amplitude * sin(TURN * (size.width / length + direction * phase + alpha)))
        wave.lineTo(size.width, size.height)
        wave.close()
        drawPath(wave, colour.copy(alpha = alpha))
    }
}
