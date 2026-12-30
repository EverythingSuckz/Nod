package rocks.wrench.nod.store

import java.io.File
import java.io.IOException
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import rocks.wrench.nod.protocol.FileChange

@Serializable
data class HistoryEntry(
    val at: Long,
    val outcome: String,
    val pcName: String,
    val subject: String? = null,
    val repo: String? = null,
    val branch: String? = null,
    val body: String? = null,
    val author: String? = null,
    val program: String? = null,
    val files: List<FileChange> = emptyList(),
    val changed: List<Long>? = null,
    val commit: String? = null,
    val why: String? = null,
)

object Outcome {
    const val APPROVED = "approved"
    const val DENIED = "denied"

    const val BATCH = "batch"

    const val LATER = "later"

    const val RETRIED = "retried"
    const val ELSEWHERE = "elsewhere"
    const val DENIED_ELSEWHERE = "denied_elsewhere"
    const val STOPPED = "stopped"
    const val EXPIRED = "expired"
    const val UNCONFIRMED = "unconfirmed"
}

class History(private val file: File, private val limit: Int = 200) {
    private val entries = ListSerializer(HistoryEntry.serializer())

    @Synchronized
    fun all(): List<HistoryEntry> = file.readAs(entries).orEmpty()

    @Synchronized
    fun add(entry: HistoryEntry) {
        try {
            file.writeAs(entries, (listOf(entry) + all()).take(limit))
        } catch (_: IOException) {
            // A full disk must not stop a commit from being signed.
        }
    }

    @Synchronized
    fun clear() {
        file.delete()
    }
}
