package rocks.wrench.nod

import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import rocks.wrench.nod.protocol.AgreeKey
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.requests.Shows
import rocks.wrench.nod.store.Keyring
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.NoScreenLock
import rocks.wrench.nod.store.SigningKeys

class FastClock(private val speed: Int = 1) : Clock {
    private val real = System.currentTimeMillis()
    private val started = System.nanoTime()

    @Volatile
    private var skipped = 0L

    override fun now() = real + skipped + (System.nanoTime() - started) / 1_000_000 * speed

    fun skip(ms: Long) {
        skipped += ms
    }
}

class FakeRelay : Dispatcher(), AutoCloseable {
    private class Listener(val socket: WebSocket, val name: String, val address: String)

    private val server = MockWebServer().also { it.dispatcher = this }
    private val listeners = CopyOnWriteArrayList<Listener>()
    val events = CopyOnWriteArrayList<Nostr.Event>()
    val kept: List<Nostr.Event> get() = events.filter { it.kind == Nostr.KEPT }
    val listening: Int get() = listeners.size
    val url: String

    @Volatile
    var working = true

    val lose = AtomicInteger()

    init {
        server.start()
        url = "ws://localhost:${server.port}"
    }

    override fun dispatch(request: RecordedRequest): MockResponse = MockResponse().withWebSocketUpgrade(
        object : WebSocketListener() {
            override fun onMessage(webSocket: WebSocket, text: String) {
                if (!working) return
                val parts = Json.parseToJsonElement(text).jsonArray
                when (parts[0].jsonPrimitive.content) {
                    "REQ" -> {
                        val address = parts[2].jsonObject.getValue("#p").jsonArray[0].jsonPrimitive.content
                        val name = parts[1].jsonPrimitive.content
                        listeners += Listener(webSocket, name, address)
                        webSocket.send("""["EOSE","$name"]""")
                    }
                    "EVENT" -> take(webSocket, parts)
                }
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
                listeners.removeIf { it.socket === webSocket }
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                listeners.removeIf { it.socket === webSocket }
            }
        },
    )

    private fun take(from: WebSocket, parts: JsonArray) {
        val event = Json.decodeFromJsonElement(Nostr.Event.serializer(), parts[1])
        events += event
        from.send("""["OK","${event.id}",true,""]""")
        if (lose.getAndUpdate { maxOf(it - 1, 0) } > 0) return
        val to = event.tags.firstOrNull { it[0] == "p" }?.get(1)
        listeners.filter { it.address == to }.forEach { it.socket.send("""["EVENT","${it.name}",${parts[1]}]""") }
    }

    override fun close() = server.shutdown()
}

class FakePush : Dispatcher(), AutoCloseable {
    private val server = MockWebServer().also { it.dispatcher = this }
    val got = LinkedBlockingQueue<RecordedRequest>()
    val address: Push

    @Volatile
    var status = 201

    init {
        server.start()
        address = Push("http://localhost:${server.port}/push", Bytes(SoftKey.generate().public), Bytes(randomBytes(16)))
    }

    override fun dispatch(request: RecordedRequest): MockResponse {
        got += request
        return MockResponse().setResponseCode(status)
    }

    fun next(): RecordedRequest? = got.poll(3, TimeUnit.SECONDS)

    override fun close() = server.shutdown()
}

class SoftKeyring : Keyring {
    val sign = SoftKey.generate()
    val batch = SoftKey.generate()
    private val links = mutableMapOf<String, SoftKey>()

    @Volatile
    var unlocked = true
    var hasScreenLock = true

    override fun signing() = if (hasScreenLock) points() else throw NoScreenLock()
    override fun points() = SigningKeys(sign.public, batch.public)
    override fun signBatch(message: ByteArray) = if (unlocked) batch.sign(message) else null

    @Synchronized
    override fun newLink(id: String): AgreeKey = SoftKey.generate().also { links[id] = it }

    @Synchronized
    override fun link(id: String): AgreeKey? = links[id]

    @Synchronized
    override fun deleteLink(id: String) {
        links.remove(id)
    }

    override fun wrap(secret: ByteArray) = Bytes(secret.reversedArray())
    override fun unwrap(wrapped: Bytes) = wrapped.raw.reversedArray()
}

class Shown : Shows {
    val log = CopyOnWriteArrayList<String>()
    val asked = LinkedBlockingQueue<Pending>()

    override suspend fun ask(pending: Pending, note: String?) {
        log += "ask ${pending.commit.subject}" + if (note != null) " again" else ""
        asked += pending
    }

    override fun late(pending: Pending) {
        log += "late ${pending.commit.subject}"
    }

    override fun outcome(pending: Pending, outcome: String) {
        log += "$outcome ${pending.commit.subject}"
    }

    override fun batch(link: Link, batch: Batch?) {
        log += if (batch == null) "batch over" else "batch ${batch.left}"
    }

    override fun cancel(id: String) {
        log += "cancel"
    }

    override fun unlinked(pc: String) {
        log += "unlinked $pc"
    }

    override fun unreadable(link: Link, why: String) {
        log += "unreadable $why"
    }

    fun next(): Pending = asked.poll(5, TimeUnit.SECONDS) ?: error("nothing was asked; so far $log")
}

fun until(what: String, limitMs: Long = 5_000, check: () -> Boolean) {
    val end = System.currentTimeMillis() + limitMs
    while (!check()) {
        if (System.currentTimeMillis() > end) error("$what never happened")
        Thread.sleep(5)
    }
}
