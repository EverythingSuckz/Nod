package rocks.wrench.nod.net

import java.util.Base64
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import rocks.wrench.nod.FakeRelay
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.until

class LineTest {
    private val http = OkHttpClient()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val relay = FakeRelay()

    @After
    fun stop() {
        scope.cancel()
        relay.close()
        http.dispatcher.executorService.shutdown()
        http.connectionPool.evictAll()
    }

    @Test
    fun junk_under_the_id_of_a_message_does_not_keep_the_message_out() {
        val heard = LinkedBlockingQueue<String>()
        val phone = Line(http, listOf(relay.url), scope) { heard += String(it) }
        until("listening") { relay.listening == 1 }
        val pc = Line(http, listOf(relay.url), scope) {}
        val real = Nostr.toAddress(phone.listen, "sealed".toByteArray(), 1)

        pc.publish(real.copy(content = Base64.getEncoder().encodeToString("junk".toByteArray())))
        repeat(2) { pc.publish(real) }

        assertEquals("junk", heard.poll(5, TimeUnit.SECONDS))
        assertEquals("sealed", heard.poll(5, TimeUnit.SECONDS))
        assertNull("a message counts once", heard.poll(300, TimeUnit.MILLISECONDS))
    }
}
