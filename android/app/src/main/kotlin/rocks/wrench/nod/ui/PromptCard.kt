package rocks.wrench.nod.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseInCubic
import androidx.compose.animation.core.EaseOutCubic
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SplitButtonDefaults
import androidx.compose.material3.SplitButtonLayout
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import rocks.wrench.nod.R
import rocks.wrench.nod.protocol.visible
import rocks.wrench.nod.requests.Pending

private const val FILES_SHOWN = 3
private const val WHY_CHARS = 300
private const val LARGE_TEXT = 1.3f

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun PromptCard(
    pending: Pending,
    busy: Boolean,
    onApprove: (batch: Boolean) -> Unit,
    onDeny: (why: String?) -> Unit,
    onLapse: () -> Unit,
    modifier: Modifier = Modifier,
    onTyping: (Boolean) -> Unit = {},
    undelivered: Boolean = false,
    now: () -> Long = System::currentTimeMillis,
    bare: Boolean = false,
    approved: Boolean = false,
    // Takes the card away without an answer. Null where the card is part of a page.
    onHide: (() -> Unit)? = null,
) {
    val request = pending.request
    var clock by remember(pending.id) { mutableLongStateOf(now()) }
    LaunchedEffect(pending.id) {
        while (clock < pending.expiresAt) {
            delay(250)
            clock = now()
        }
        onLapse()
    }
    val lifetime = (request.ttl * 1000).coerceAtLeast(1)
    val left = ((pending.expiresAt - clock).coerceAtLeast(0)).toFloat() / lifetime
    val late = pending.late(clock)
    // A late yes is for this commit alone.
    val offer = request.offer?.takeIf { it.makesSense && !late }
    var all by remember(pending.id) { mutableStateOf(false) }
    val reason = remember(pending.id) { Reason() }
    val free = !busy && !approved
    // Once the PC stopped waiting there is nobody to read it.
    val canSay = !late && !request.test
    val deny = {
        reason.typing = false
        onDeny(reason.text.trim().takeIf { reason.open && canSay && it.isNotEmpty() })
    }

    CardShell(bare, modifier.fillMaxWidth().testTag("prompt")) {
        Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            AnimatedContent(
                targetState = pending,
                modifier = Modifier.weight(1f, fill = false),
                contentKey = { it.id },
                transitionSpec = {
                    (fadeIn(tween(240, delayMillis = 70, easing = EaseOutCubic)) +
                        slideInVertically(tween(320, easing = EaseOutCubic)) { it / 5 }) togetherWith
                        (fadeOut(tween(130)) + slideOutVertically(tween(200, easing = EaseInCubic)) { -it / 6 }) using
                        SizeTransform(clip = false)
                },
                label = "request",
            ) { showing ->
                var open by remember { mutableStateOf(false) }
                Column(Modifier.animateContentSize(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        DrainingRing(if (late) 0f else left, Modifier.size(72.dp)) { Badge(showing, late) }
                        Column(
                            Modifier.weight(1f).padding(end = if (onHide != null) 16.dp else 0.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text(
                                Format.lead(showing),
                                style = MaterialTheme.typography.titleSmall,
                                color = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.testTag("prompt-title"),
                            )
                            if (late) {
                                Text(
                                    "${Format.pc(showing)} stopped waiting",
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.testTag("prompt-late"),
                                )
                            } else {
                                Text(
                                    Format.clock(pending.expiresAt, clock),
                                    style = MaterialTheme.typography.titleLarge.copy(fontFeatureSettings = "tnum"),
                                    fontWeight = FontWeight.SemiBold,
                                    modifier = Modifier.testTag("prompt-countdown"),
                                )
                            }
                        }
                    }
                    // One list for everything, so nothing scrolls inside something that scrolls.
                    Asked(showing, open, onOpen = { open = true }, Modifier.weight(1f, fill = false))
                    if (open) Toggle("Show fewer", up = true) { open = false }
                    val warnings = Format.warnings(showing.request)
                    if (warnings.isNotEmpty()) {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            for ((about, text) in warnings) Problem(R.drawable.ic_warning, text, "prompt-$about")
                        }
                    }
                }
            }
            if (offer != null) {
                FilterChip(
                    selected = all,
                    onClick = { all = !all },
                    enabled = free,
                    label = { Text(Format.batchChip(offer)) },
                    leadingIcon = {
                        val mark = if (all) R.drawable.ic_check else R.drawable.ic_layers
                        Icon(painterResource(mark), contentDescription = null, Modifier.size(FilterChipDefaults.IconSize))
                    },
                    modifier = Modifier.testTag("batch"),
                )
            }
            if (undelivered) {
                Problem(R.drawable.ic_cloud_off, "Could not reach the PC. Try again.", "prompt-note")
            }
            if (canSay) WhyField(reason, free, onTyping, onSend = deny)
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                DenyButton(reason.takeIf { canSay }, free, deny)
                Button(
                    onClick = {
                        reason.typing = false
                        onApprove(all && offer != null)
                    },
                    enabled = free,
                    contentPadding = PaddingValues(horizontal = 16.dp),
                    modifier = Modifier.weight(1f).height(56.dp).testTag("approve"),
                ) {
                    if (!busy) {
                        val mark = if (approved) R.drawable.ic_check else R.drawable.ic_fingerprint
                        Icon(painterResource(mark), contentDescription = null, modifier = Modifier.size(20.dp))
                        Spacer(Modifier.width(8.dp))
                    }
                    val label = when {
                        approved -> "Approved"
                        busy -> "Sending"
                        else -> Format.approveLabel(offer, all, late)
                    }
                    AnimatedContent(label, transitionSpec = { fadeIn(tween(160)) togetherWith fadeOut(tween(90)) }, label = "approve") {
                        Text(it, fontWeight = FontWeight.SemiBold, maxLines = 1)
                    }
                }
            }
        }
        if (onHide != null) {
            IconButton(
                onClick = {
                    reason.typing = false
                    onHide()
                },
                modifier = Modifier.align(Alignment.TopEnd).padding(4.dp).testTag("hide"),
            ) {
                Icon(
                    painterResource(R.drawable.ic_close),
                    contentDescription = "Hide without answering",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

// `typing` is whether the keyboard is wanted.
private class Reason {
    var text by mutableStateOf("")
    var open by mutableStateOf(false)
    var typing by mutableStateOf(false)

    fun toggle() {
        open = !open
        typing = open
    }

    fun stopTyping() {
        typing = false
        if (text.isBlank()) open = false
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun DenyButton(reason: Reason?, enabled: Boolean, onDeny: () -> Unit) {
    val tall = SplitButtonDefaults.MediumContainerHeight
    val roomy = LocalDensity.current.fontScale < LARGE_TEXT
    val face: @Composable RowScope.() -> Unit = {
        if (roomy) {
            Icon(painterResource(R.drawable.ic_block), contentDescription = null, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
        }
        Text("Deny", maxLines = 1)
    }
    if (reason == null) {
        FilledTonalButton(
            onClick = onDeny,
            enabled = enabled,
            contentPadding = PaddingValues(horizontal = 24.dp),
            modifier = Modifier.height(tall).testTag("deny"),
            content = face,
        )
        return
    }
    SplitButtonLayout(
        leadingButton = {
            SplitButtonDefaults.TonalLeadingButton(
                onClick = onDeny,
                enabled = enabled,
                shapes = SplitButtonDefaults.leadingButtonShapesFor(tall),
                contentPadding = PaddingValues(start = 18.dp, end = 14.dp),
                modifier = Modifier.height(tall).testTag("deny"),
                content = face,
            )
        },
        trailingButton = {
            SplitButtonDefaults.TonalTrailingButton(
                checked = reason.open,
                onCheckedChange = { reason.toggle() },
                enabled = enabled,
                shapes = SplitButtonDefaults.trailingButtonShapesFor(tall),
                contentPadding = PaddingValues(horizontal = 14.dp),
                modifier = Modifier.height(tall).testTag("why").semantics { contentDescription = "Deny with a reason" },
            ) {
                Icon(painterResource(R.drawable.ic_comment), contentDescription = null, modifier = Modifier.size(20.dp))
            }
        },
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WhyField(reason: Reason, enabled: Boolean, onTyping: (Boolean) -> Unit, onSend: () -> Unit) {
    val typing by rememberUpdatedState(onTyping)
    LaunchedEffect(reason.typing) { typing(reason.typing) }
    DisposableEffect(reason) { onDispose { typing(false) } }
    if (!reason.open) return
    val focus = remember { FocusRequester() }
    val focused = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // The floating card gets the keyboard only once its window has been given the focus.
    val inFront = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(reason.typing, inFront) {
        if (!reason.typing) {
            focused.clearFocus()
        } else if (inFront) {
            focus.requestFocus()
            keyboard?.show()
        }
    }
    val up = WindowInsets.isImeVisible
    var wasUp by remember { mutableStateOf(false) }
    LaunchedEffect(up) {
        if (wasUp && !up) reason.stopTyping()
        wasUp = up
    }
    OutlinedTextField(
        value = reason.text,
        onValueChange = { reason.text = it.take(WHY_CHARS) },
        enabled = enabled,
        placeholder = { Text("Why not? Whoever asked reads this.") },
        shape = RoundedCornerShape(20.dp),
        maxLines = 3,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Send),
        keyboardActions = KeyboardActions { if (reason.text.isNotBlank()) onSend() },
        modifier = Modifier
            .fillMaxWidth()
            .focusRequester(focus)
            .onFocusChanged { if (it.isFocused) reason.typing = true }
            .testTag("why-text"),
    )
}

@Composable
private fun FromTheCommit(pending: Pending) {
    val body = Format.body(pending)
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Title(Format.title(pending), Modifier.testTag("prompt-subject"), maxLines = 4)
        if (body.isNotEmpty()) {
            val scroll = rememberScrollState()
            Text(
                body,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier
                    .heightIn(max = 132.dp)
                    .fadeEnds(scroll, MaterialTheme.colorScheme.surfaceContainerHigh)
                    .verticalScroll(scroll)
                    .testTag("prompt-body"),
            )
        }
        Author(Format.by(pending.commit), Modifier.testTag("prompt-by"))
        for (line in Format.odd(pending.commit)) {
            Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Badge(pending: Pending, late: Boolean) {
    val colours = MaterialTheme.colorScheme
    val icon = when {
        late -> R.drawable.ic_hourglass
        pending.request.test -> R.drawable.ic_notifications
        else -> when (Format.change(pending.commit)) {
            Change.FEATURE -> R.drawable.ic_feature
            Change.FIX -> R.drawable.ic_fix
            Change.DOCS -> R.drawable.ic_docs
            Change.TEST -> R.drawable.ic_test
            Change.SPEED -> R.drawable.ic_bolt
            Change.UPKEEP -> R.drawable.ic_tools
            Change.UNDO -> R.drawable.ic_undo
            Change.MERGE -> R.drawable.ic_merge
            Change.TAG -> R.drawable.ic_tag
            Change.OTHER -> R.drawable.ic_commit
        }
    }
    val plate = if (late) colours.surfaceContainerHighest else colours.primaryContainer
    val ink = if (late) colours.onSurfaceVariant else colours.onPrimaryContainer
    Mark(icon, 50.dp, MaterialShapes.Cookie9Sided.toShape(), plate, ink)
}

@Composable
private fun Problem(icon: Int, text: String, tag: String) {
    val colour = MaterialTheme.colorScheme.error
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(painterResource(icon), contentDescription = null, tint = colour, modifier = Modifier.size(18.dp))
        Text(text, style = MaterialTheme.typography.bodyMedium, color = colour, modifier = Modifier.testTag(tag))
    }
}

@Composable
private fun Asked(pending: Pending, open: Boolean, onOpen: () -> Unit, modifier: Modifier) {
    val request = pending.request
    val files = pending.files
    val more = Format.moreFiles(files, request.changed)
    val shown = remember(files, open) { if (open) files else files.take(FILES_SHOWN) }
    val hidden = shown.size < files.size
    val ending = hidden || more > 0
    val scroll = rememberLazyListState()
    val plate = MaterialTheme.colorScheme.surfaceContainerHighest
    LazyColumn(
        modifier.fadeEnds(scroll, MaterialTheme.colorScheme.surfaceContainerHigh).testTag("prompt-details"),
        state = scroll,
    ) {
        item { FromTheCommit(pending) }
        if (request.test) return@LazyColumn
        item { Spacer(Modifier.height(16.dp)) }
        item { FromThePc(pending, Modifier.plate(plate, first = true, last = shown.isEmpty())) }
        itemsIndexed(shown, contentType = { _, _ -> "file" }) { at, file ->
            Box(Modifier.plate(plate, last = at == shown.lastIndex && !ending).padding(top = if (at == 0) 14.dp else 8.dp)) {
                FileRow(file)
            }
        }
        if (shown.isNotEmpty() && ending) {
            item {
                Box(Modifier.plate(plate, last = true).padding(top = 8.dp)) {
                    if (hidden) Toggle("All ${Format.files(files.size + more)}", up = false, onOpen) else MoreFiles(more)
                }
            }
        }
    }
}

// Each row brings its own piece of the plate, so a long list only draws the rows in view.
private fun Modifier.plate(colour: Color, first: Boolean = false, last: Boolean = false): Modifier {
    val top = if (first) 20.dp else 0.dp
    val bottom = if (last) 20.dp else 0.dp
    return fillMaxWidth()
        .background(colour, RoundedCornerShape(top, top, bottom, bottom))
        .padding(start = 16.dp, end = 16.dp, top = if (first) 16.dp else 0.dp, bottom = if (last) 16.dp else 0.dp)
}

// What the PC says about it. A program there could lie, so its plate has the PC's name on it.
@Composable
private fun FromThePc(pending: Pending, modifier: Modifier) {
    val request = pending.request
    Column(modifier, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Fact(R.drawable.ic_pc, Format.pc(pending), "Reported by ${Format.pc(pending)}", "prompt-reported")
            request.repo?.let { Fact(R.drawable.ic_repo, visible(it), "Repository ${visible(it)}", "prompt-repo") }
            request.branch?.takeIf { request.repo != null }?.let {
                Fact(R.drawable.ic_branch, visible(it), "Branch ${visible(it)}", "prompt-branch")
            }
        }
        request.changed?.let { (_, added, removed) -> ChangeBar(added, removed) }
    }
}

@Composable
private fun Toggle(text: String, up: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 40.dp)
            .testTag("prompt-all-files"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally),
    ) {
        val colour = MaterialTheme.colorScheme.primary
        Text(text, style = MaterialTheme.typography.labelLarge, color = colour)
        Icon(
            painterResource(R.drawable.ic_chevron_right),
            contentDescription = null,
            tint = colour,
            modifier = Modifier.size(20.dp).rotate(if (up) -90f else 90f),
        )
    }
}

@Composable
private fun CardShell(bare: Boolean, modifier: Modifier, content: @Composable BoxScope.() -> Unit) {
    if (bare) {
        Box(modifier, content = content)
    } else {
        Surface(
            modifier = modifier,
            shape = RoundedCornerShape(36.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            tonalElevation = 3.dp,
        ) { Box(content = content) }
    }
}

@Composable
fun AnswerDone(approved: Boolean, modifier: Modifier = Modifier, bare: Boolean = false) {
    val plate = if (approved) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error
    val mark = if (approved) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onError
    val pop = remember { Animatable(0.3f) }
    val drawn = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        launch { pop.animateTo(1f, spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessMediumLow)) }
        delay(120)
        drawn.animateTo(1f, tween(380))
    }
    CardShell(bare, modifier.testTag("prompt-done")) {
        Row(
            Modifier.padding(horizontal = 24.dp, vertical = 20.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterHorizontally),
        ) {
            Canvas(Modifier.size(56.dp)) {
                scale(pop.value) {
                    drawCircle(plate)
                    fun stroke(vararg points: Pair<Float, Float>) = Path().apply {
                        moveTo(size.width * points[0].first, size.height * points[0].second)
                        for ((x, y) in points.drop(1)) lineTo(size.width * x, size.height * y)
                    }
                    val strokes = if (approved) {
                        listOf(stroke(0.28f to 0.52f, 0.44f to 0.67f, 0.73f to 0.36f))
                    } else {
                        listOf(stroke(0.34f to 0.34f, 0.66f to 0.66f), stroke(0.66f to 0.34f, 0.34f to 0.66f))
                    }
                    strokes.forEachIndexed { index, whole ->
                        val part = (drawn.value * strokes.size - index).coerceIn(0f, 1f)
                        val measure = PathMeasure().apply { setPath(whole, false) }
                        val shown = Path()
                        measure.getSegment(0f, measure.length * part, shown, true)
                        drawPath(shown, mark, style = Stroke(5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
                    }
                }
            }
            Text(
                if (approved) "Approved" else "Denied",
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
fun HiddenNote(modifier: Modifier = Modifier) {
    Surface(modifier.testTag("hidden-note"), shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHigh, tonalElevation = 3.dp) {
        Row(
            Modifier.padding(horizontal = 20.dp, vertical = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Icon(painterResource(R.drawable.ic_notifications), contentDescription = null, Modifier.size(20.dp), MaterialTheme.colorScheme.primary)
            Text("Hidden in notifications", style = MaterialTheme.typography.titleSmall)
        }
    }
}
