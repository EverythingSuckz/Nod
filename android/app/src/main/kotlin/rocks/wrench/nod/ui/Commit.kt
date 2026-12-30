package rocks.wrench.nod.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import rocks.wrench.nod.R
import rocks.wrench.nod.protocol.FileChange
import rocks.wrench.nod.protocol.visible

@Composable
fun Title(title: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    Text(
        buildAnnotatedString {
            append(title)
            addStyle(SpanStyle(color = MaterialTheme.colorScheme.primary), 0, Format.prefix(title))
        },
        style = MaterialTheme.typography.headlineSmall,
        fontWeight = FontWeight.SemiBold,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier,
    )
}

@Composable
fun Author(by: String, modifier: Modifier = Modifier) {
    val colours = MaterialTheme.colorScheme
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.size(24.dp).clip(CircleShape).background(colours.tertiaryContainer), contentAlignment = Alignment.Center) {
            Text(
                by.take(1).uppercase(),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Bold,
                color = colours.onTertiaryContainer,
                modifier = Modifier.clearAndSetSemantics {},
            )
        }
        Text(by, style = MaterialTheme.typography.bodyMedium, color = colours.onSurfaceVariant, modifier = modifier)
    }
}

@Composable
fun Fact(icon: Int, text: String, spoken: String, tag: String) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.testTag(tag).clearAndSetSemantics { contentDescription = spoken },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(painterResource(icon), contentDescription = null, tint = colours.primary, modifier = Modifier.size(18.dp))
        Text(text, style = MaterialTheme.typography.labelLarge, color = colours.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

private val dark @Composable get() = MaterialTheme.colorScheme.surface.luminance() < 0.5f
private val green @Composable get() = if (dark) Color(0xFF81C995) else Color(0xFF1E7D34)
private val red @Composable get() = if (dark) Color(0xFFF28B82) else Color(0xFFC5221F)

@Composable
fun ChangeBar(added: Long, removed: Long) {
    Row(
        Modifier.testTag("prompt-counts").clearAndSetSemantics { contentDescription = "$added lines added, $removed removed" },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            Modifier.weight(1f).height(10.dp).clip(CircleShape).background(MaterialTheme.colorScheme.outlineVariant),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            // The smaller side stays visible next to a large one.
            val least = (added + removed) * 0.04f
            if (added > 0) Box(Modifier.weight(added.toFloat().coerceAtLeast(least)).fillMaxHeight().background(green))
            if (removed > 0) Box(Modifier.weight(removed.toFloat().coerceAtLeast(least)).fillMaxHeight().background(red))
        }
        Text("+$added", style = MaterialTheme.typography.labelLarge, color = green)
        Text("-$removed", style = MaterialTheme.typography.labelLarge, color = red)
    }
}

@Composable
private fun TypePlate(type: String) {
    val colours = MaterialTheme.colorScheme
    val (plate, ink) = when (type.hashCode().mod(3)) {
        0 -> colours.primaryContainer to colours.onPrimaryContainer
        1 -> colours.secondaryContainer to colours.onSecondaryContainer
        else -> colours.tertiaryContainer to colours.onTertiaryContainer
    }
    Box(
        Modifier.heightIn(min = 22.dp).widthIn(min = 40.dp).clip(RoundedCornerShape(6.dp)).background(plate).padding(horizontal = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        if (type.isEmpty()) {
            Icon(painterResource(R.drawable.ic_docs), contentDescription = null, tint = ink, modifier = Modifier.size(14.dp))
        } else {
            Text(
                type,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold,
                color = ink,
                modifier = Modifier.clearAndSetSemantics {},
            )
        }
    }
}

@Composable
fun FileRow(file: FileChange, twoLines: Boolean = false) {
    val colours = MaterialTheme.colorScheme
    val path = visible(file.path)
    val name = path.substringAfterLast('/')
    val folder = path.removeSuffix(name)
    Row(
        Modifier.fillMaxWidth().testTag("file"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        TypePlate(Format.type(path))
        if (twoLines) {
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.bodyLarge)
                if (folder.isNotEmpty()) {
                    Text(
                        folder.trimEnd('/'),
                        style = MaterialTheme.typography.bodySmall,
                        color = colours.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.StartEllipsis,
                    )
                }
            }
        } else {
            Text(
                buildAnnotatedString {
                    append(path)
                    addStyle(SpanStyle(color = colours.onSurfaceVariant), 0, folder.length)
                },
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.StartEllipsis,
                modifier = Modifier.weight(1f),
            )
        }
        val counts = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum")
        file.added?.takeIf { it > 0 }?.let { Text("+$it", style = counts, color = green) }
        file.removed?.takeIf { it > 0 }?.let { Text("-$it", style = counts, color = red) }
    }
}

@Composable
fun MoreFiles(count: Long) {
    Text("and ${Format.files(count)} more", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

// Paints over it in the colour `behind`: a see-through layer would cost more in every frame.
fun Modifier.fadeEnds(scroll: ScrollableState, behind: Color) = drawWithCache {
    val clear = behind.copy(alpha = 0f)
    val above = minOf(20.dp.toPx(), size.height / 2)
    val below = size.height - minOf(48.dp.toPx(), size.height / 2)
    val top = Brush.verticalGradient(listOf(behind, clear), startY = 0f, endY = above)
    val bottom = Brush.verticalGradient(listOf(clear, behind), startY = below, endY = size.height)
    onDrawWithContent {
        drawContent()
        if (scroll.canScrollBackward) drawRect(top, size = Size(size.width, above))
        if (scroll.canScrollForward) drawRect(bottom, topLeft = Offset(0f, below))
    }
}
