package rocks.wrench.nod.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import rocks.wrench.nod.R

class Notice(val names: String, val paragraphs: List<String>)

// Lines broken to fit a wide page, which a phone would break a second time.
private val WRAPPED = Regex("""(?<=[^\n]{50})\n(?![*-]|Copyright)""")
private val INDENT = Regex("(?m)^[ \\t]+")

// The file scripts/notices.ps1 writes: two empty lines between notices, one inside them.
fun notices(file: String): List<Notice> = file.trimEnd().split("\n\n\n").drop(1).map {
    val (names, _, text) = it.split("\n", limit = 3)
    Notice(names, text.split("\n\n").map { paragraph -> paragraph.replace(INDENT, "").replace(WRAPPED, " ") })
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Licences(onClose: () -> Unit) {
    val assets = LocalContext.current.assets
    val notices by produceState(emptyList<Notice>()) {
        value = withContext(Dispatchers.IO) { notices(assets.open("notices.txt").bufferedReader().use { it.readText() }) }
    }
    var open by remember { mutableStateOf<Notice?>(null) }
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        LazyColumn(
            Modifier.fillMaxSize().testTag("licences-text"),
            contentPadding = PaddingValues(start = 24.dp, end = 24.dp, bottom = 24.dp),
        ) {
            item {
                Text(
                    "Licences",
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(bottom = 12.dp),
                )
            }
            for (notice in notices) {
                val shown = notice == open
                item {
                    Row(
                        Modifier.fillMaxWidth().clickable { open = if (shown) null else notice }.padding(vertical = 14.dp),
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        Text(
                            notice.names,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = if (shown) Int.MAX_VALUE else 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        Icon(
                            painterResource(R.drawable.ic_chevron_right),
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.rotate(if (shown) 90f else 0f),
                        )
                    }
                }
                if (shown) {
                    items(notice.paragraphs) {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(bottom = 8.dp),
                        )
                    }
                }
            }
        }
    }
}
