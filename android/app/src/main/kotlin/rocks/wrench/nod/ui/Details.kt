package rocks.wrench.nod.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import rocks.wrench.nod.R
import rocks.wrench.nod.store.HistoryEntry

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun Details(entry: HistoryEntry, onClose: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        LazyColumn(
            Modifier.fillMaxWidth().testTag("details"),
            contentPadding = PaddingValues(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    val (icon, plate, ink) = look(entry.outcome)
                    Mark(icon, 56.dp, MaterialShapes.Cookie9Sided.toShape(), plate, ink)
                    Column {
                        Text(
                            Format.outcome(entry.outcome),
                            style = MaterialTheme.typography.titleMedium,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.testTag("details-outcome"),
                        )
                        Text(
                            Format.moment(entry.at),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            entry.why?.let { why ->
                item {
                    Row(
                        Modifier.testTag("details-why").clearAndSetSemantics { contentDescription = "You said: $why" },
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            painterResource(R.drawable.ic_comment),
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(20.dp),
                        )
                        Text(why, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Title(entry.subject?.ifEmpty { null } ?: "No message", Modifier.testTag("details-subject"))
                    entry.body?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    entry.author?.let { Author(it) }
                }
            }
            item {
                Surface(shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest) {
                    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Fact(R.drawable.ic_pc, entry.pcName, "Asked by ${entry.pcName}", "details-pc")
                            entry.program?.let { Fact(R.drawable.ic_program, it, "Made with $it", "details-program") }
                            entry.repo?.let { Fact(R.drawable.ic_repo, it, "Repository $it", "details-repo") }
                            entry.branch?.let { Fact(R.drawable.ic_branch, it, "Branch $it", "details-branch") }
                            entry.commit?.let { Fact(R.drawable.ic_commit, Format.short(it), "Signed as ${Format.short(it)}", "details-commit") }
                        }
                        entry.changed?.let { (_, added, removed) -> ChangeBar(added, removed) }
                    }
                }
            }
            if (entry.files.isNotEmpty()) {
                val more = Format.moreFiles(entry.files, entry.changed)
                item {
                    Text(
                        Format.files(entry.files.size + more),
                        style = MaterialTheme.typography.titleSmall,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                items(entry.files) { FileRow(it, twoLines = true) }
                if (more > 0) item { MoreFiles(more) }
            }
        }
    }
}
