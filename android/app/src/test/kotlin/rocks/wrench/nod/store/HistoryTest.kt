package rocks.wrench.nod.store

import rocks.wrench.nod.protocol.FileChange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class HistoryTest {
    @get:Rule
    val folder = TemporaryFolder()

    private fun entry(n: Long) = HistoryEntry(at = n, outcome = Outcome.APPROVED, pcName = "DESKTOP", subject = "Commit $n")

    @Test
    fun entries_come_back_newest_first_and_survive_a_reload() {
        val file = File(folder.root, "sub/history.json")
        val history = History(file)
        assertTrue(history.all().isEmpty())
        history.add(entry(1))
        history.add(entry(2))
        assertEquals(listOf(2L, 1L), History(file).all().map { it.at })
        assertEquals("Commit 2", History(file).all().first().subject)
        assertFalse(File(file.path + ".tmp").exists())
    }

    @Test
    fun what_an_older_nod_wrote_is_still_read() {
        val file = File(folder.root, "history.json")
        file.writeText("""[{"at":1,"outcome":"approved","pcName":"DESKTOP","subject":"One","repo":"Nod"}]""")
        assertEquals(HistoryEntry(1, Outcome.APPROVED, "DESKTOP", "One", "Nod"), History(file).all().single())
        History(file).add(entry(2).copy(files = listOf(FileChange("src/a.rs", 1, 2)), changed = listOf(1, 1, 2)))
        assertEquals(listOf(FileChange("src/a.rs", 1, 2)), History(file).all().first().files)
    }

    @Test
    fun only_the_newest_are_kept() {
        val history = History(File(folder.root, "history.json"), limit = 5)
        for (n in 1L..12L) history.add(entry(n))
        assertEquals(listOf(12L, 11L, 10L, 9L, 8L), history.all().map { it.at })
    }

    @Test
    fun a_damaged_file_starts_the_history_again() {
        val file = File(folder.root, "history.json")
        file.writeText("{not json")
        val history = History(file)
        assertTrue(history.all().isEmpty())
        history.add(entry(1))
        assertEquals(1, history.all().size)
        history.clear()
        assertTrue(history.all().isEmpty())
    }
}
