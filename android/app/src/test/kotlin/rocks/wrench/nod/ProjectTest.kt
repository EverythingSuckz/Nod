package rocks.wrench.nod

import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class ProjectTest {
    @Test
    fun the_shared_vectors_file_is_reachable() {
        val vectors = File("../../protocol/vectors.json")
        assertTrue("run from android/app: ${vectors.absolutePath}", vectors.isFile)
        assertTrue(vectors.readText().contains("\"hpke\""))
    }
}
