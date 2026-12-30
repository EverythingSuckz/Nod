package rocks.wrench.nod.ui

import android.Manifest
import android.graphics.Matrix
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.asComposePath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.graphics.shapes.Morph
import androidx.graphics.shapes.RoundedPolygon
import androidx.graphics.shapes.toPath
import kotlinx.coroutines.launch
import rocks.wrench.nod.R
import kotlin.math.abs
import kotlin.math.roundToInt

@Composable
fun Appearing(content: @Composable () -> Unit) {
    val state = remember { MutableTransitionState(false).apply { targetState = true } }
    AnimatedVisibility(
        visibleState = state,
        enter = fadeIn() + slideInVertically { it / 6 },
    ) { content() }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private enum class Step(val icon: Int, val shape: RoundedPolygon, val title: String, val body: String, val action: String) {
    WELCOME(
        R.drawable.ic_nod,
        MaterialShapes.Sunny,
        "Nothing commits without you",
        "You say yes with your fingerprint.",
        "Next",
    ),
    NOTIFICATIONS(
        R.drawable.ic_notifications,
        MaterialShapes.Clover4Leaf,
        "Let Nod reach you",
        "Requests arrive as notifications.",
        "Turn on notifications",
    ),
    OVERLAY(
        R.drawable.ic_layers,
        MaterialShapes.Cookie6Sided,
        "Answer from any app",
        "Requests can float over what you are doing.",
        "Allow",
    ),
}

@Composable
private fun Hero(steps: List<Step>, pager: PagerState, size: Dp) {
    val turning by rememberInfiniteTransition(label = "hero").animateFloat(
        initialValue = -8f,
        targetValue = 8f,
        animationSpec = infiniteRepeatable(tween(4_000), RepeatMode.Reverse),
        label = "turn",
    )
    val position = (pager.currentPage + pager.currentPageOffsetFraction).coerceIn(0f, steps.lastIndex.toFloat())
    val from = position.toInt()
    val morph = remember(from) { Morph(steps[from].shape, steps[minOf(from + 1, steps.lastIndex)].shape) }
    val nearest = position.roundToInt()
    val settled = 1f - abs(position - nearest) * 2f
    val plate = MaterialTheme.colorScheme.primaryContainer

    Box(
        Modifier
            .size(size)
            .graphicsLayer { rotationZ = turning + (1f - settled) * 30f }
            .drawBehind {
                val outline = morph.toPath(position - from)
                outline.transform(Matrix().apply { setScale(this@drawBehind.size.width, this@drawBehind.size.height) })
                drawPath(outline.asComposePath(), plate)
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            painterResource(steps[nearest].icon),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onPrimaryContainer,
            modifier = Modifier.size(size / 2).graphicsLayer {
                val grown = 0.35f + 0.65f * settled
                scaleX = grown
                scaleY = grown
                alpha = settled
                rotationZ = -(turning + (1f - settled) * 30f)
            },
        )
    }
}

@Composable
private fun Words(steps: List<Step>, pager: PagerState, compact: Boolean, modifier: Modifier) {
    HorizontalPager(
        state = pager,
        modifier = modifier,
        verticalAlignment = if (compact) Alignment.CenterVertically else Alignment.Top,
    ) { index ->
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                steps[index].title,
                style = if (compact) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.headlineLarge,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
            )
            Text(
                steps[index].body,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun Dots(count: Int, page: Int) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        repeat(count) { index ->
            val selected = page == index
            val width by animateDpAsState(if (selected) 28.dp else 8.dp, label = "dot")
            Box(
                Modifier
                    .padding(horizontal = 4.dp)
                    .height(8.dp)
                    .width(width)
                    .clip(CircleShape)
                    .background(if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant),
            )
        }
    }
}

@Composable
fun Onboarding(notificationsAllowed: Boolean, overlayOn: Boolean, onOverlay: () -> Unit, onDone: () -> Unit) {
    val names = rememberSaveable {
        ArrayList(
            listOfNotNull(
                Step.WELCOME,
                Step.NOTIFICATIONS.takeIf { !notificationsAllowed },
                Step.OVERLAY.takeIf { !overlayOn },
            ).map { it.name },
        )
    }
    val steps = remember(names) { names.map(Step::valueOf) }
    val pager = rememberPagerState { steps.size }
    val scope = rememberCoroutineScope()
    val page = pager.currentPage
    val step = steps[page]
    val next: () -> Unit = {
        if (page == steps.lastIndex) onDone() else scope.launch { pager.animateScrollToPage(page + 1) }
    }
    val askNotifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { next() }
    var askedOverlay by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(overlayOn) { if (overlayOn && askedOverlay) onDone() }

    val main = @Composable { modifier: Modifier ->
        Button(
            onClick = {
                when (step) {
                    Step.WELCOME -> next()
                    Step.NOTIFICATIONS -> askNotifications.launch(Manifest.permission.POST_NOTIFICATIONS)
                    Step.OVERLAY -> {
                        askedOverlay = true
                        onOverlay()
                    }
                }
            },
            modifier = modifier.testTag("onboarding-next"),
        ) { Text(if (steps.size == 1) "Get started" else step.action, fontWeight = FontWeight.SemiBold) }
    }
    val later = @Composable {
        if (step != Step.WELCOME) TextButton(onClick = next, modifier = Modifier.testTag("onboarding-later")) { Text("Not now") }
    }

    BoxWithConstraints(Modifier.fillMaxSize().systemBarsPadding().testTag("onboarding")) {
        if (maxWidth > maxHeight) {
            Row(
                Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                Box(Modifier.weight(0.38f), contentAlignment = Alignment.Center) { Hero(steps, pager, 148.dp) }
                Column(Modifier.weight(0.62f).fillMaxHeight()) {
                    Words(steps, pager, compact = true, modifier = Modifier.weight(1f))
                    Row(
                        Modifier.fillMaxWidth().padding(top = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Dots(steps.size, page)
                        Spacer(Modifier.weight(1f))
                        later()
                        main(Modifier.height(56.dp))
                    }
                }
            }
        } else {
            Column(Modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Spacer(Modifier.weight(0.6f))
                Hero(steps, pager, 184.dp)
                Spacer(Modifier.height(40.dp))
                Words(steps, pager, compact = false, modifier = Modifier.weight(1f))
                Dots(steps.size, page)
                Spacer(Modifier.height(24.dp))
                main(Modifier.fillMaxWidth().height(56.dp))
                Box(Modifier.height(56.dp), contentAlignment = Alignment.Center) { later() }
            }
        }
    }
}
