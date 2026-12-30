package rocks.wrench.nod.net

import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import rocks.wrench.nod.Clock
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.randomBytes

// One conversation over several relays: said to all of them, heard once.
class Line(
    private val http: OkHttpClient,
    val relays: List<String>,
    private val scope: CoroutineScope,
    private val onBody: (ByteArray) -> Unit,
) {
    private companion object {
        val PAUSES = longArrayOf(500, 1_500, 4_000, 10_000)
    }

    val listen: ByteArray = randomBytes(32)
    private val outbox = mutableListOf<Nostr.Event>()
    private val heard = ConcurrentHashMap.newKeySet<String>()
    private val taken = MutableStateFlow<Set<String>>(emptySet())
    private var closed = false
    private val ends = relays.map { End(it) }

    init {
        ends.forEach { it.connect() }
    }

    private inner class End(private val address: String) : WebSocketListener() {
        private var socket: WebSocket? = null
        private var tries = 0
        private var retry: Job? = null

        fun connect() {
            http.newWebSocket(Request.Builder().url(address).build(), this)
        }

        fun send(event: Nostr.Event) {
            socket?.send(Nostr.publish(event))
        }

        fun close() {
            retry?.cancel()
            socket?.close(1000, null)
            socket = null
        }

        override fun onOpen(webSocket: WebSocket, response: Response): Unit = synchronized(this@Line) {
            if (closed) {
                webSocket.close(1000, null)
                return
            }
            socket = webSocket
            tries = 0
            // Listens first, so an answer to what is said next cannot be missed.
            webSocket.send(Nostr.listen("in", listen))
            outbox.forEach(::send)
        }

        override fun onMessage(webSocket: WebSocket, text: String) {
            when (val said = Nostr.hear(text)) {
                // By what it holds, because a relay can send junk under the id of a real message.
                is Nostr.Heard.Got -> if (said.event.isFor(listen) && heard.add(said.event.content)) {
                    try {
                        onBody(said.event.body())
                    } catch (_: Malformed) {
                    }
                }
                is Nostr.Heard.Taken -> if (said.ok) synchronized(this@Line) { taken.value += said.id }
                else -> {}
            }
        }

        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = lost()

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            webSocket.close(1000, null)
            lost()
        }

        private fun lost(): Unit = synchronized(this@Line) {
            socket = null
            if (closed || retry?.isActive == true) return
            val pause = PAUSES[tries.coerceAtMost(PAUSES.size - 1)]
            tries += 1
            retry = scope.launch {
                delay(pause)
                synchronized(this@Line) { if (!closed) connect() }
            }
        }
    }

    fun publish(event: Nostr.Event): Unit = synchronized(this) {
        if (closed) return
        outbox += event
        ends.forEach { it.send(event) }
    }

    fun took(event: Nostr.Event): Boolean = event.id in taken.value

    suspend fun waitTaken(event: Nostr.Event, limitMs: Long): Boolean =
        withTimeoutOrNull(limitMs) { taken.first { event.id in it } } != null

    fun close() = synchronized(this) {
        closed = true
        ends.forEach { it.close() }
    }
}

// At most one open line for each PC, so a row of commits does not connect again for each.
class Lines(
    private val http: OkHttpClient,
    private val clock: Clock,
    private val scope: CoroutineScope,
    private val onBody: (name: String, body: ByteArray) -> Unit,
) {
    private class Open(val line: Line, var until: Long)

    private val open = mutableMapOf<String, Open>()

    @Synchronized
    fun open(name: String, relays: List<String>, until: Long): Line {
        open[name]?.let {
            if (it.line.relays == relays) {
                it.until = maxOf(it.until, until)
                return it.line
            }
            it.line.close()
        }
        val made = Open(Line(http, relays, scope) { body -> onBody(name, body) }, until)
        open[name] = made
        scope.launch {
            while (!isOver(name, made)) delay(500)
            made.line.close()
        }
        return made.line
    }

    // Taken off the list in the same step, so nobody is handed a line about to close.
    @Synchronized
    private fun isOver(name: String, made: Open): Boolean {
        if (clock.now() < made.until) return false
        if (open[name] === made) open.remove(name)
        return true
    }

    @Synchronized
    fun keepUntil(name: String, until: Long) {
        open[name]?.until = until
    }

    @Synchronized
    fun close(name: String) {
        open.remove(name)?.let {
            it.until = 0
            it.line.close()
        }
    }
}
