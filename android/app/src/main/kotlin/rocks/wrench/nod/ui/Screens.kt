package rocks.wrench.nod.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.delay
import rocks.wrench.nod.BuildConfig
import rocks.wrench.nod.R
import rocks.wrench.nod.linking.LinkState
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.push.Buzz
import rocks.wrench.nod.store.HistoryEntry
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.update.Update

private const val WHERE_THE_CODE_IS = "Open Nod there and choose Link a phone."

@Composable
fun Card(
    modifier: Modifier = Modifier,
    colour: Color = MaterialTheme.colorScheme.surfaceContainer,
    content: @Composable () -> Unit,
) {
    val shown by animateColorAsState(colour, label = "card")
    Surface(modifier = modifier.fillMaxWidth().animateContentSize(), shape = RoundedCornerShape(28.dp), color = shown) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) { content() }
    }
}

@Composable
fun Mark(icon: Int, size: Dp, shape: Shape, plate: Color, tint: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(size).clip(shape).background(plate), contentAlignment = Alignment.Center) {
        Icon(painterResource(icon), contentDescription = null, tint = tint, modifier = Modifier.size(size / 2))
    }
}

@Composable
fun Warning(title: String, body: String, action: String, tag: String, onAction: () -> Unit) {
    Card(colour = MaterialTheme.colorScheme.errorContainer, modifier = Modifier.testTag(tag)) {
        Text(title, style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onErrorContainer)
        Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer)
        Button(
            onClick = onAction,
            colors = ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.onErrorContainer,
                contentColor = MaterialTheme.colorScheme.errorContainer,
            ),
        ) { Text(action) }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun UpdateCard(update: Update, onUpdate: () -> Unit) {
    if (update is Update.Unknown || update is Update.Looking || update is Update.Newest) return
    val colours = MaterialTheme.colorScheme
    Card(modifier = Modifier.testTag("update")) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Mark(R.drawable.ic_update, 56.dp, MaterialShapes.Cookie9Sided.toShape(), colours.secondaryContainer, colours.onSecondaryContainer)
            Column {
                Text(Format.update(update), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                Text("You have ${BuildConfig.VERSION_NAME}.", style = MaterialTheme.typography.bodyMedium, color = colours.onSurfaceVariant)
            }
        }
        when (update) {
            is Update.Fetching -> {
                val level by animateFloatAsState(update.percent / 100f, label = "fetched")
                LinearWavyProgressIndicator({ level }, Modifier.fillMaxWidth().padding(vertical = 4.dp))
            }
            is Update.Installing -> LinearWavyProgressIndicator(Modifier.fillMaxWidth().padding(vertical = 4.dp))
            else -> Button(onClick = onUpdate, modifier = Modifier.fillMaxWidth().testTag("get-update")) {
                Text("Update", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun ticking(until: Long): Long {
    // Read afresh when the end time changes, or a new timer would count from an old time.
    var now by remember(until) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(until) {
        while (now < until) {
            delay(1_000)
            now = System.currentTimeMillis()
        }
    }
    return now
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun Unlinked(onScan: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).padding(top = 64.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Mark(R.drawable.ic_nod, 144.dp, MaterialShapes.Sunny.toShape(), colours.primaryContainer, colours.onPrimaryContainer)
        Spacer(Modifier.height(32.dp))
        Text("Link your PC", style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(8.dp))
        Text(
            WHERE_THE_CODE_IS,
            style = MaterialTheme.typography.bodyLarge,
            color = colours.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(32.dp))
        Button(onClick = onScan, modifier = Modifier.fillMaxWidth().height(56.dp).testTag("scan")) {
            Icon(painterResource(R.drawable.ic_qr_code_scanner), contentDescription = null, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text("Scan the code", fontWeight = FontWeight.SemiBold)
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun Ready(links: List<Link>) {
    val colours = MaterialTheme.colorScheme
    Card(modifier = Modifier.testTag("linked")) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Mark(R.drawable.ic_check, 56.dp, MaterialShapes.Sunny.toShape(), colours.primary, colours.onPrimary)
            Column {
                Text("Nod is on", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                Text(Format.ready(links.map { it.pc }), style = MaterialTheme.typography.bodyMedium, color = colours.onSurfaceVariant)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun BatchCard(pc: String, batch: Batch, onStop: () -> Unit) {
    val until = batch.expiresAt * 1000
    val now = ticking(until)
    if (!batch.alive(now / 1000)) return
    val left = ((until - now).toFloat() / (until - batch.lastAt * 1000).coerceAtLeast(1)).coerceIn(0f, 1f)
    val level = animateFloatAsState(left, tween(1_000, easing = LinearEasing), label = "level")
    Surface(
        modifier = Modifier.fillMaxWidth().testTag("batch-open"),
        shape = RoundedCornerShape(28.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(
            Modifier.fillMaxWidth().liquid({ level.value }, wavePhase(2_600), MaterialTheme.colorScheme.tertiaryContainer).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Signing without asking", style = MaterialTheme.typography.titleMedium)
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    Format.clock(until, now),
                    style = MaterialTheme.typography.displayLarge.copy(fontFeatureSettings = "tnum"),
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f).testTag("batch-clock"),
                )
                Button(
                    onClick = onStop,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.onTertiaryContainer,
                        contentColor = MaterialTheme.colorScheme.tertiaryContainer,
                    ),
                    modifier = Modifier.padding(bottom = 10.dp).testTag("batch-stop"),
                ) { Text("Stop now", fontWeight = FontWeight.SemiBold) }
            }
            Text(Format.batchLeft(batch, pc), style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
fun NoRequests() {
    Segment(0, 1) {
        Text(
            "No requests yet",
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(vertical = 20.dp),
        )
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun NoticeDialog(
    icon: Int,
    title: String,
    body: String,
    action: String,
    tag: String,
    onAction: () -> Unit,
    onDismiss: () -> Unit = onAction,
) {
    Dialog(onDismissRequest = onDismiss) {
        Surface(
            shape = RoundedCornerShape(36.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            modifier = Modifier.fillMaxWidth().testTag(tag),
        ) {
            Column(
                Modifier.padding(horizontal = 24.dp).padding(top = 32.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                val colours = MaterialTheme.colorScheme
                Mark(icon, 88.dp, MaterialShapes.Cookie9Sided.toShape(), colours.secondaryContainer, colours.onSecondaryContainer)
                Spacer(Modifier.height(4.dp))
                Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
                Text(
                    body,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(8.dp))
                Button(onClick = onAction, modifier = Modifier.fillMaxWidth().height(56.dp).testTag("$tag-action")) {
                    Text(action, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}

@Composable
fun Confirm(title: String, body: String, action: String, tag: String, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(body) },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    onConfirm()
                },
                modifier = Modifier.testTag(tag),
            ) { Text(action) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
fun ClearHistory(onClear: () -> Unit) {
    var asking by rememberSaveable { mutableStateOf(false) }
    TextButton(onClick = { asking = true }, modifier = Modifier.testTag("clear-history")) { Text("Clear history") }
    if (asking) {
        Confirm("Clear history?", "Past requests are removed from this phone.", "Clear", "clear-confirm", { asking = false }, onClear)
    }
}

@Composable
fun SectionLabel(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 8.dp, top = 8.dp),
    )
}

@Composable
fun Segments(content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp), content = content)
}

private fun plate(index: Int, count: Int): Shape {
    val top = if (index == 0) 24.dp else 6.dp
    val bottom = if (index == count - 1) 24.dp else 6.dp
    return RoundedCornerShape(topStart = top, topEnd = top, bottomStart = bottom, bottomEnd = bottom)
}

private val inside = Modifier.padding(horizontal = 16.dp, vertical = 14.dp)

@Composable
fun Segment(index: Int, count: Int, onClick: (() -> Unit)? = null, content: @Composable () -> Unit) {
    Surface(modifier = Modifier.fillMaxWidth(), shape = plate(index, count), color = MaterialTheme.colorScheme.surfaceContainer) {
        Box((if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).then(inside)) { content() }
    }
}

@Composable
private fun Line(title: String, body: String?, end: @Composable () -> Unit) {
    Row(inside, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            if (body != null) Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        end()
    }
}

@Composable
fun ActionRow(
    index: Int,
    count: Int,
    title: String,
    body: String?,
    tag: String,
    icon: Int = R.drawable.ic_chevron_right,
    label: String? = null,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().testTag(tag),
        shape = plate(index, count),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Line(title, body) {
            Icon(painterResource(icon), contentDescription = label, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
fun SwitchRow(index: Int, count: Int, title: String, body: String, on: Boolean, tag: String, onChange: (Boolean) -> Unit) {
    Surface(
        checked = on,
        onCheckedChange = onChange,
        modifier = Modifier.fillMaxWidth().testTag(tag).semantics { role = Role.Switch },
        shape = plate(index, count),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Line(title, body) { Switch(checked = on, onCheckedChange = null) }
    }
}

// Each choice is drawn as it feels, and a tap plays it.
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun BuzzRow(index: Int, count: Int, chosen: Buzz, onChoose: (Buzz) -> Unit) {
    Segment(index, count) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Vibration", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                Buzz.entries.forEach { buzz ->
                    ToggleButton(
                        checked = buzz == chosen,
                        onCheckedChange = { onChoose(buzz) },
                        modifier = Modifier.weight(1f).testTag("buzz-${buzz.name}").semantics { role = Role.RadioButton },
                        shapes = when (buzz) {
                            Buzz.entries.first() -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                            Buzz.entries.last() -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                            else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                        },
                        colors = ToggleButtonDefaults.toggleButtonColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHighest),
                        contentPadding = PaddingValues(horizontal = 4.dp, vertical = 10.dp),
                    ) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Beats(buzz)
                            val style = LocalTextStyle.current
                            Text(buzz.title, maxLines = 1, autoSize = TextAutoSize.StepBased(10.sp, style.fontSize, 1.sp))
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Beats(buzz: Buzz) {
    val colour = LocalContentColor.current
    Row(Modifier.height(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        val on = buzz.beats.filterIndexed { at, _ -> at % 2 == 1 }
        if (on.isEmpty()) Box(Modifier.size(20.dp, 2.dp).background(colour.copy(alpha = 0.5f), CircleShape))
        on.forEach { Box(Modifier.size((it / 25).coerceAtLeast(8).toInt().dp, 8.dp).background(colour, CircleShape)) }
    }
}

@Composable
fun look(outcome: String): Triple<Int, Color, Color> {
    val colours = MaterialTheme.colorScheme
    return when (outcome) {
        Outcome.APPROVED, Outcome.RETRIED, Outcome.LATER, Outcome.ELSEWHERE ->
            Triple(R.drawable.ic_check, colours.primaryContainer, colours.onPrimaryContainer)
        Outcome.BATCH -> Triple(R.drawable.ic_bolt, colours.tertiaryContainer, colours.onTertiaryContainer)
        Outcome.DENIED, Outcome.DENIED_ELSEWHERE -> Triple(R.drawable.ic_close, colours.errorContainer, colours.onErrorContainer)
        Outcome.UNCONFIRMED -> Triple(R.drawable.ic_cloud_off, colours.surfaceContainerHighest, colours.onSurfaceVariant)
        else -> Triple(R.drawable.ic_schedule, colours.surfaceContainerHighest, colours.onSurfaceVariant)
    }
}

@Composable
fun HistoryRow(entry: HistoryEntry, now: Long) {
    val colours = MaterialTheme.colorScheme
    val (icon, plate, mark) = look(entry.outcome)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Mark(icon, 40.dp, CircleShape, plate, mark)
        Spacer(Modifier.size(14.dp))
        Column(Modifier.weight(1f)) {
            Text(entry.subject?.takeIf { it.isNotEmpty() } ?: "No message", style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val where = listOfNotNull(Format.outcome(entry.outcome), entry.repo).joinToString(" \u00b7 ")
            Text(where, style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.size(12.dp))
        Text(Format.time(entry.at, now), style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant)
    }
}

@Composable
private fun Step(
    title: String,
    body: String?,
    titleTag: String = "link-title",
    lead: @Composable (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit = {},
) {
    Column(
        Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        lead?.invoke()
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                title,
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
                modifier = Modifier.testTag(titleTag),
            )
            if (body != null) {
                Text(
                    body,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        }
        content()
    }
}

@Composable
private fun CodePlate(code: String) {
    Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.fillMaxWidth()) {
        Text(
            Format.code(code),
            style = MaterialTheme.typography.displayLarge,
            fontWeight = FontWeight.Bold,
            letterSpacing = 3.sp,
            textAlign = TextAlign.Center,
            color = MaterialTheme.colorScheme.onPrimaryContainer,
            modifier = Modifier.padding(vertical = 28.dp).testTag("link-code"),
        )
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun LinkSheet(state: LinkState, onStop: () -> Unit, onRetry: () -> Unit, scanner: @Composable () -> Unit) {
    Box(Modifier.fillMaxWidth().padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
        AnimatedContent(
            targetState = state,
            contentKey = { it::class },
            transitionSpec = { fadeIn() + scaleIn(initialScale = 0.94f) togetherWith fadeOut() },
            label = "linking",
        ) { state ->
            when (state) {
                LinkState.Idle -> Step("Scan the code on your PC", WHERE_THE_CODE_IS) {
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .aspectRatio(1f)
                            .clip(MaterialTheme.shapes.extraLarge)
                            .background(MaterialTheme.colorScheme.surfaceContainerHighest)
                            .testTag("scanner"),
                        contentAlignment = Alignment.Center,
                    ) { scanner() }
                }
                LinkState.Connecting -> Step(
                    title = "Connecting",
                    body = null,
                    titleTag = "link-connecting",
                    lead = { LoadingIndicator(Modifier.size(64.dp)) },
                ) {
                    OutlinedButton(onClick = onStop, modifier = Modifier.fillMaxWidth()) { Text("Cancel") }
                }
                is LinkState.Comparing -> Step(
                    "Is this the number on your PC?",
                    "If it is, choose Same number on ${state.pc}.",
                ) {
                    CodePlate(state.code)
                    OutlinedButton(onClick = onStop, modifier = Modifier.fillMaxWidth().height(56.dp).testTag("link-cancel")) { Text("Cancel") }
                }
                is LinkState.Linked -> Step("Linked with ${state.pc}", null, titleTag = "link-done", lead = {
                    val colours = MaterialTheme.colorScheme
                    Mark(R.drawable.ic_check, 72.dp, MaterialShapes.Sunny.toShape(), colours.primary, colours.onPrimary)
                })
                is LinkState.Failed -> {
                    val (what, next) = Format.failure(state.reason)
                    Step(what, next, titleTag = "link-failed") {
                        Button(onClick = onRetry, modifier = Modifier.fillMaxWidth().height(56.dp).testTag("scan-again")) {
                            Text("Scan again", fontWeight = FontWeight.SemiBold)
                        }
                        TextButton(onClick = onStop) { Text("Close") }
                    }
                }
            }
        }
    }
}
