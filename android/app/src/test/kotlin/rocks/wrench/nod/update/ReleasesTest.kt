package rocks.wrench.nod.update

import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import rocks.wrench.nod.protocol.hex

class ReleasesTest {
    private val server = MockWebServer()
    private val at = server.url("").toString().removeSuffix("/")
    private val releases = Releases(OkHttpClient(), at, at)
    private val phone = listOf("arm64-v8a", "armeabi-v7a", "armeabi")
    private val app = ByteArray(300_000) { 7 }

    @After
    fun stop() = server.close()

    private fun digest(bytes: ByteArray) = "sha256:" + hex(MessageDigest.getInstance("SHA-256").digest(bytes))

    private fun answer(tag: String = "v0.2.0", name: String = "Nod-android-arm64.apk", size: Long = 300_000, digest: String? = digest(app)) =
        """{"tag_name":"$tag","draft":false,"assets":[{"name":"$name","size":$size,"digest":${digest?.let { "\"$it\"" }}}]}"""

    @Test
    fun only_a_later_version_counts() {
        for ((mine, newer) in listOf("0.1.0" to true, "0.9.9" to true, "0.10.0" to false, "0.10.1" to false, "1.0.0" to false)) {
            assertEquals(mine, newer, Releases.newer(answer(tag = "v0.10.0"), mine, phone) != null)
        }
    }

    @Test
    fun a_phone_gets_the_file_for_its_processor() {
        val both = """{"tag_name":"v0.2.0","assets":[
            {"name":"Nod-windows-x64-setup.exe","size":3,"digest":"sha256:a"},
            {"name":"Nod-android-armv7.apk","size":2,"digest":"sha256:b"},
            {"name":"Nod-android-arm64.apk","size":1,"digest":"sha256:C"}]}"""
        assertEquals(Release("0.2.0", "Nod-android-arm64.apk", 1, "c"), Releases.newer(both, "0.1.0", phone))
        assertEquals("Nod-android-armv7.apk", Releases.newer(both, "0.1.0", listOf("armeabi-v7a"))?.file)
        assertNull(Releases.newer(both, "0.1.0", listOf("x86_64")))
    }

    @Test
    fun a_release_nod_cannot_use_is_passed_over() {
        for (odd in listOf(answer(tag = "nightly"), answer(tag = "v0.2.0/../x"), answer(digest = null), answer(size = 1L shl 40), answer(name = "other.apk"))) {
            assertNull(odd, Releases.newer(odd, "0.1.0", phone))
        }
    }

    @Test
    fun without_a_release_there_is_nothing_new() {
        server.enqueue(MockResponse().setResponseCode(404))
        assertNull(releases.newer("0.1.0", phone))
        server.enqueue(MockResponse().setResponseCode(403))
        assertEquals("GitHub answered 403.", assertThrows(Refused::class.java) { releases.newer("0.1.0", phone) }.message)
    }

    @Test
    fun the_file_has_to_be_the_one_github_names() {
        server.enqueue(MockResponse().setBody(answer()))
        val release = releases.newer("0.1.0", phone)!!
        fun serve(bytes: ByteArray) {
            server.enqueue(MockResponse().setResponseCode(302).setHeader("Location", "/file"))
            server.enqueue(MockResponse().setBody(Buffer().write(bytes)))
        }
        serve(app)
        val got = ByteArrayOutputStream()
        val seen = mutableListOf<Int>()
        releases.fetch(release, got, seen::add)
        assertArrayEquals(app, got.toByteArray())
        assertEquals(seen.sorted(), seen)
        assertEquals(100, seen.last())
        assertEquals("/releases/latest", server.takeRequest().path)
        assertEquals("/releases/download/v0.2.0/Nod-android-arm64.apk", server.takeRequest().path)

        for (wrong in listOf(ByteArray(300_000) { 8 }, app + 7, app.copyOf(299_999))) {
            serve(wrong)
            assertThrows(Refused::class.java) { releases.fetch(release, ByteArrayOutputStream()) {} }
        }
    }
}
