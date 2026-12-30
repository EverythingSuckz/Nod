package rocks.wrench.nod

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import rocks.wrench.nod.linking.Keeper
import rocks.wrench.nod.linking.LinkState
import rocks.wrench.nod.linking.Linking
import rocks.wrench.nod.linking.PushAddresses
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.net.PushSender
import rocks.wrench.nod.protocol.Aes
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.POINT_SIZE
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.SshSig
import rocks.wrench.nod.protocol.concat
import rocks.wrench.nod.protocol.hkdfExpand
import rocks.wrench.nod.protocol.hmac
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.requests.Inbox
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.requests.Responder
import rocks.wrench.nod.requests.Shows
import rocks.wrench.nod.store.History
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.LinkStore

// The app without Android, driven by lines of text, so the PC's own tests can talk to it. See
// `the_real_phone_code_and_this_one_understand_each_other` in crates/nod-core/tests/flow.rs.
private class StandInPhone(folder: File) : Shows, PushAddresses {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val http = OkHttpClient()
    private val clock = Clock { System.currentTimeMillis() }
    private val keys = SoftKeyring()
    private val links = LinkStore(File(folder, "links.json"))
    private val inbox = Inbox(clock, File(folder, "inbox.json"))
    private val history = History(File(folder, "history.json"))
    private val lines = Lines(http, clock, scope) { id, sealed -> scope.launch { responder.receive(id, sealed) } }
    private val keeper = Keeper(clock, scope, links, inbox, keys, this, lines, ::cancel)
    private val responder: Responder =
        Responder(clock, scope, links, inbox, keys, lines, PushSender(http, clock), this, history, keeper::drop)
    private val linking = Linking(clock, links, keys, this, lines, keeper, "Kotlin phone")

    private val pushKey = SoftKey.generate()
    private val auth = randomBytes(16)
    private val google = MockWebServer().apply {
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val id = request.path!!.removePrefix("/")
                val sealed = opened(request.body.readByteArray())
                scope.launch { responder.receive(id, sealed) }
                return MockResponse().setResponseCode(201)
            }
        }
        start()
    }

    @Volatile
    private var tap = "leave"

    private fun say(text: String) = synchronized(this) { println(text) }

    private fun opened(body: ByteArray): ByteArray {
        val salt = body.copyOf(16)
        val start = 21 + POINT_SIZE
        val sender = body.copyOfRange(21, start)
        val info = concat("WebPush: info\u0000".toByteArray(), pushKey.public, sender)
        val prk = hmac(salt, hkdfExpand(hmac(auth, pushKey.agree(sender)), info, 32))
        val aes = Aes(
            hkdfExpand(prk, "Content-Encoding: aes128gcm\u0000".toByteArray(), 16),
            hkdfExpand(prk, "Content-Encoding: nonce\u0000".toByteArray(), 12),
        )
        val plain = aes.open(body.copyOfRange(start, body.size))
        return plain.copyOf(plain.indexOfLast { it != 0.toByte() })
    }

    override suspend fun register(id: String, pc: String, sender: ByteArray) =
        Push("http://127.0.0.1:${google.port}/$id", Bytes(pushKey.public), Bytes(auth))

    override fun unregister(id: String) = Unit

    private fun approve(pending: Pending, batch: Boolean) {
        val signature = keys.sign.sign(SshSig.toSign(pending.commit.raw))
        scope.launch { responder.approve(pending.id, signature, batch) }
    }

    override suspend fun ask(pending: Pending, note: String?) {
        say("asked ${pending.commit.subject}")
        when (tap) {
            "approve" -> approve(pending, false)
            "batch" -> approve(pending, true)
            "deny" -> scope.launch { responder.deny(pending.id) }
            "say why" -> scope.launch { responder.deny(pending.id, "Split it in two") }
            "whole" -> scope.launch {
                inbox.waiting.first { it.single().files.size > pending.files.size }
                approve(pending, false)
            }
        }
    }

    override fun late(pending: Pending) = say("late ${pending.commit.subject}")
    override fun outcome(pending: Pending, outcome: String) = say("ended $outcome ${pending.commit.subject}")
    override fun batch(link: Link, batch: Batch?) = say(if (batch == null) "batch over" else "batch open ${batch.left}")
    override fun cancel(id: String) = say("cancelled")
    override fun unlinked(pc: String) = say("unlinked $pc")
    override fun unreadable(link: Link, why: String) = say("unreadable $why")

    fun told(line: String) {
        val (word, rest) = line.split(' ', limit = 2).let { it[0] to it.getOrElse(1) { "" } }
        when (word) {
            "link" -> {
                scope.launch { linking.run(rest) }
                scope.launch {
                    linking.state.collect {
                        when (it) {
                            is LinkState.Comparing -> say("number ${it.code}")
                            is LinkState.Linked -> say("linked ${it.pc}")
                            is LinkState.Failed -> say("failed ${it.reason}")
                            else -> {}
                        }
                    }
                }
            }
            "tap" -> tap = rest
            "approve" -> approve(inbox.waiting.value.first(), false)
            "files" -> say("files ${history.all().first().files.size}")
            "count" -> say("links ${links.links.value.size}")
            "stop" -> links.links.value.forEach { responder.stopBatch(it.id) }
        }
    }

    fun stop() {
        google.shutdown()
        http.dispatcher.executorService.awaitTermination(0, TimeUnit.SECONDS)
    }
}

fun main() {
    val folder = kotlin.io.path.createTempDirectory("nod-phone").toFile()
    val phone = StandInPhone(folder)
    generateSequence(::readLine).forEach(phone::told)
    phone.stop()
    folder.deleteRecursively()
    kotlin.system.exitProcess(0)
}
