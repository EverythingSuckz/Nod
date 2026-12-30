package rocks.wrench.nod.requests

import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import rocks.wrench.nod.FakePush
import rocks.wrench.nod.FakeRelay
import rocks.wrench.nod.FastClock
import rocks.wrench.nod.Shown
import rocks.wrench.nod.SoftKeyring
import rocks.wrench.nod.net.Line
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.net.PushSender
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.BatchKind
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.FileChange
import rocks.wrench.nod.protocol.Flagged
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.How
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.Offer
import rocks.wrench.nod.protocol.P256
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.SshSig
import rocks.wrench.nod.protocol.ToPc
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.WhichKey
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.seconds
import rocks.wrench.nod.store.History
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.LinkStore
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.until

private const val TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
private const val PARENT = "3f9c21e0000000000000000000000000000000aa"

private fun commit(subject: String, parent: String = PARENT, time: Long = 1_766_480_000, tree: String = TREE) =
    "tree $tree\nparent $parent\nauthor Alex <alex@example.com> $time +0000\ncommitter Alex <alex@example.com> $time +0000\n\n$subject\n"
        .toByteArray()

class ResponderTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val http = OkHttpClient()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val relay = FakeRelay()
    private val push = FakePush()
    private val keys = SoftKeyring()
    private val shown = Shown()
    private val pcKey = SoftKey.generate()
    private var dropped: Link? = null

    @After
    fun stop() {
        scope.cancel()
        relay.close()
        push.close()
        http.dispatcher.executorService.shutdown()
        http.connectionPool.evictAll()
    }

    private inner class Phone(speed: Int = 1, private val moz: Push? = null) {
        val clock = FastClock(speed)
        val links = LinkStore(File(folder.root, "links.json"))
        val inboxFile = File(folder.root, "inbox.json")
        val inbox = Inbox(clock, inboxFile)
        val history = History(File(folder.root, "history.json"))
        private val lines = Lines(http, clock, scope) { id, body -> scope.launch { responder.receive(id, body) } }
        val responder: Responder =
            Responder(clock, scope, links, inbox, keys, lines, PushSender(http, clock), shown, history) { dropped = it }
        private val phoneKey = keys.newLink("one").public
        val heard = LinkedBlockingQueue<Pair<ToPc, ByteArray>>()
        val pc = Line(http, listOf(relay.url), scope) { heard += Messages.openFromPhone(pcKey, phoneKey, it) }

        init {
            links.put(
                Link("one", "DESKTOP", Bytes(pcKey.public), Bytes(pcKey.public), listOf(relay.url), clock.now(), keys.wrap(randomBytes(32)), push.address, true),
            )
        }

        fun seal(message: ToPhone, attached: ByteArray = ByteArray(0), by: SoftKey = pcKey) =
            Messages.sealToPhone(by, phoneKey, message, attached)

        fun request(ttl: Long = 110, offer: Offer? = null, test: Boolean = false, big: Boolean = false, relays: List<String> = listOf(relay.url)) =
            ToPhone.Request(
                id = Bytes(randomBytes(16)), at = clock.seconds(), ttl = ttl, pc = "DESKTOP", by = "Claude Code", repo = "Nod", branch = "main",
                reply = Bytes(pc.listen), moz = moz, relays = relays, offer = offer, test = test, big = big,
            )

        fun arrives(message: ToPhone, attached: ByteArray = ByteArray(0)) = scope.launch { responder.receive("one", seal(message, attached)) }

        private val counted = mutableSetOf<ToPc>()

        private fun poll(ms: Long): Pair<ToPc, ByteArray>? {
            while (true) {
                val said = heard.poll(ms, TimeUnit.MILLISECONDS) ?: return null
                if (counted.add(said.first)) return said
            }
        }

        fun next(): Pair<ToPc, ByteArray> = poll(5_000) ?: error("the PC heard nothing; the phone showed ${shown.log}")
        fun seen() = next().first as ToPc.Seen
        fun quiet() = assertNull(poll(300))

        fun tell(seen: ToPc.Seen, message: ToPhone, attached: ByteArray = ByteArray(0)) =
            pc.publish(Nostr.toAddress(seen.listen.raw, seal(message, attached), clock.seconds()))

        fun finish(raw: ByteArray, key: WhichKey, seen: ToPc.Seen): ByteArray {
            val (message, signature) = next()
            val answer = message as ToPc.Answer
            assertTrue(answer.yes)
            assertEquals(key, answer.key)
            val point = if (key == WhichKey.SIGN) keys.sign.public else keys.batch.public
            assertTrue("a signature git would take", P256.verify(point, SshSig.toSign(raw), signature))
            tell(seen, ToPhone.Done(answer.id, How.RECEIVED))
            return signature
        }

        fun approve(pending: Pending, batch: Boolean = false) = scope.launch {
            responder.approve(pending.id, keys.sign.sign(SshSig.toSign(pending.commit.raw)), batch)
        }

        fun ended(outcome: String, subject: String) = until("$outcome $subject; log ${shown.log}") { "$outcome $subject" in shown.log }
    }

    private fun signedId(raw: ByteArray, point: ByteArray, signature: ByteArray) =
        GitObject.parse(raw).signedId(SshSig.armored(point, signature))

    @Test
    fun a_commit_is_shown_then_signed_and_the_pc_says_it_has_it() {
        val phone = Phone()
        val raw = commit("fix: stop the retry loop")
        phone.arrives(phone.request(), raw)
        val seen = phone.seen()
        assertFalse(seen.want)
        val pending = shown.next()
        assertArrayEquals(raw, pending.commit.raw)
        phone.approve(pending)
        val signature = phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "fix: stop the retry loop")
        assertTrue(phone.inbox.waiting.value.isEmpty())
        with(phone.history.all().single()) {
            assertEquals(Outcome.APPROVED, outcome)
            assertEquals("DESKTOP", pcName)
            assertEquals("Nod", repo)
            assertEquals("Alex", author)
            assertEquals("Claude Code", program)
            assertEquals(signedId(raw, keys.sign.public, signature), commit)
        }
    }

    @Test
    fun files_the_push_had_no_room_for_are_fetched_and_remembered() {
        val phone = Phone()
        val raw = commit("many")
        val request = phone.request().copy(files = listOf("a.txt"), lines = listOf(listOf(1L, 0L)), changed = listOf(3, 6, 1))
        phone.arrives(request, raw)
        val seen = phone.seen()
        assertTrue(seen.want)
        assertEquals(listOf(FileChange("a.txt", 1, 0)), shown.next().files)
        phone.tell(seen, ToPhone.Whole(request.id, listOf("a.txt", "b.txt", "c.txt"), listOf(listOf(1L, 0L), listOf(2L, 1L), listOf(3L, 0L))), raw)
        until("the whole list") { phone.inbox.waiting.value.single().files.size == 3 }
        until("the whole list on disk") {
            // Windows cannot replace a file that java.io holds open, so look at a copy.
            val copy = File("${phone.inboxFile.path}.copy")
            runCatching { Files.copy(phone.inboxFile.toPath(), copy.toPath(), StandardCopyOption.REPLACE_EXISTING) }
            val again = Inbox(phone.clock, copy)
            again.restore { id, sealed -> Messages.openFromPc(keys.link(id)!!, pcKey.public, sealed) }
            again.waiting.value.singleOrNull()?.files?.size == 3
        }
        phone.approve(phone.inbox.waiting.value.single())
        phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "many")
        assertEquals(FileChange("b.txt", 2, 1), phone.history.all().single().files[1])
    }

    @Test
    fun a_deny_carries_no_signature() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one"))
        val seen = phone.seen()
        val pending = shown.next()
        scope.launch { phone.responder.deny(pending.id) }
        val (answer, attached) = phone.next()
        assertFalse((answer as ToPc.Answer).yes)
        assertEquals(0, attached.size)
        phone.tell(seen, ToPhone.Done(answer.id, How.RECEIVED))
        phone.ended(Outcome.DENIED, "one")
    }

    @Test
    fun a_deny_can_say_why_as_long_as_somebody_is_there_to_read_it() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one"))
        val seen = phone.seen()
        val pending = shown.next()
        scope.launch { phone.responder.deny(pending.id, "Split it") }
        val answer = phone.next().first as ToPc.Answer
        assertEquals("Split it", answer.why)
        phone.tell(seen, ToPhone.Done(answer.id, How.RECEIVED))
        phone.ended(Outcome.DENIED, "one")
        assertEquals("Split it", phone.history.all().first().why)

        phone.arrives(phone.request(ttl = 1), commit("two"))
        phone.seen()
        val late = shown.next()
        until("the PC to stop waiting") { late.late(phone.clock.now()) }
        scope.launch { phone.responder.deny(late.id, "Too late") }
        phone.ended(Outcome.DENIED, "two")
        assertNull(phone.history.all().first().why)
    }

    @Test
    fun a_commit_too_long_for_the_push_is_fetched() {
        val phone = Phone()
        val raw = commit("long\n\n" + "words ".repeat(3_000))
        val request = phone.request(big = true)
        phone.arrives(request)
        val seen = phone.seen()
        assertTrue(seen.want)
        phone.tell(seen, ToPhone.Whole(request.id), raw)
        val pending = shown.next()
        assertArrayEquals(raw, pending.commit.raw)
        val again = Inbox(phone.clock, phone.inboxFile)
        again.restore { id, sealed -> Messages.openFromPc(keys.link(id)!!, pcKey.public, sealed) }
        assertArrayEquals(raw, again.waiting.value.single().commit.raw)
    }

    @Test
    fun what_is_said_before_the_pc_listens_is_said_again() {
        val phone = Phone()
        val raw = commit("long\n\n" + "words ".repeat(3_000))
        val request = phone.request(big = true)
        relay.lose.set(1)
        phone.arrives(request)
        val seen = phone.seen()
        phone.tell(seen, ToPhone.Whole(request.id), raw)
        val pending = shown.next()
        relay.lose.set(1)
        phone.approve(pending)
        phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "long")
    }

    @Test
    fun an_answer_from_somewhere_else_takes_the_request_away() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one"))
        val seen = phone.seen()
        phone.tell(seen, ToPhone.Done(seen.id, How.ELSEWHERE))
        phone.ended(Outcome.ELSEWHERE, "one")
        val pending = shown.next()
        runBlocking { assertNull(phone.responder.approve(pending.id, ByteArray(64))) }
        phone.quiet()
    }

    @Test
    fun the_same_request_twice_is_shown_once() {
        val phone = Phone()
        val request = phone.request()
        repeat(3) { phone.arrives(request, commit("one")) }
        shown.next()
        phone.seen()
        phone.quiet()
        assertEquals(1, shown.log.count { it.startsWith("ask") })
    }

    @Test
    fun what_is_old_or_not_from_the_pc_is_ignored() = runBlocking<Unit> {
        val phone = Phone()
        val old = phone.request().let { it.copy(at = it.at - it.ttl - 400) }
        phone.responder.receive("one", phone.seal(old, commit("old")))
        phone.responder.receive("one", phone.seal(phone.request(), commit("forged"), by = SoftKey.generate()))
        phone.responder.receive("two", phone.seal(phone.request(), commit("no such link")))
        phone.responder.receive("one", randomBytes(400))
        phone.quiet()
        assertTrue(shown.log.toString(), shown.log.isEmpty())
    }

    @Test
    fun what_is_not_a_commit_is_never_shown_for_signing() {
        val phone = Phone()
        phone.arrives(phone.request(), "tree nonsense\n\nx".toByteArray())
        phone.seen()
        until("a note") { shown.log.any { it.startsWith("unreadable") } }
        assertTrue(phone.inbox.waiting.value.isEmpty())
    }

    @Test
    fun with_no_relay_the_answer_goes_by_push() {
        val phone = Phone(moz = push.address)
        val raw = commit("one")
        val request = phone.request(relays = listOf("ws://localhost:1"))
        phone.arrives(request, raw)
        phone.approve(shown.next())
        val pushed = push.next()
        assertNotNull(pushed)
        assertEquals("aes128gcm", pushed!!.getHeader("Content-Encoding"))
        assertTrue(pushed.getHeader("Authorization")!!.startsWith("vapid t="))
        phone.arrives(ToPhone.Done(request.id, How.RECEIVED))
        phone.ended(Outcome.APPROVED, "one")
    }

    @Test
    fun with_no_way_back_the_request_stays_for_another_try() {
        val phone = Phone(speed = 20)
        phone.arrives(phone.request(ttl = 600, relays = listOf("ws://localhost:1")), commit("one"))
        val pending = shown.next()
        phone.approve(pending)
        until("a second ask") { "ask one again" in shown.log }
        assertTrue(pending.id in phone.responder.undelivered.value)
        assertEquals(listOf(pending.id), phone.inbox.waiting.value.map { it.id })
        assertTrue(phone.inbox.answering.value.isEmpty())
        assertTrue(phone.history.all().isEmpty())
    }

    @Test
    fun an_answer_is_repeated_until_a_pc_that_lost_its_connection_is_back() {
        val phone = Phone(speed = 10)
        phone.arrives(phone.request(ttl = 600), commit("one"))
        val seen = phone.seen()
        phone.approve(shown.next())
        val answer = phone.next().first as ToPc.Answer
        val back = phone.clock.now() + 12_000
        while (phone.clock.now() < back) Thread.sleep(10)
        phone.heard.clear()
        assertEquals(answer, phone.heard.poll(1, TimeUnit.SECONDS)?.first)
        phone.tell(seen, ToPhone.Done(answer.id, How.RECEIVED))
        phone.ended(Outcome.APPROVED, "one")
    }

    @Test
    fun an_answer_nobody_confirms_is_said_to_be_so_and_covers_the_next_try() {
        val phone = Phone(speed = 20)
        phone.arrives(phone.request(ttl = 600), commit("one", time = 1_766_480_000))
        phone.seen()
        phone.approve(shown.next())
        phone.next()
        phone.ended(Outcome.UNCONFIRMED, "one")
        val again = commit("one", time = 1_766_480_300)
        phone.arrives(phone.request(ttl = 600), again)
        phone.finish(again, WhichKey.BATCH, phone.seen())
        phone.ended(Outcome.RETRIED, "one")
    }

    @Test
    fun a_late_approval_signs_the_next_try_of_that_commit_once() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one", time = 1_766_480_000))
        phone.seen()
        val pending = shown.next()
        phone.clock.skip(120_000)
        phone.responder.lapse(pending.id)
        phone.responder.lapse(pending.id)
        assertEquals(1, shown.log.count { it == "late one" })
        assertEquals("it stays", listOf(pending.id), phone.inbox.waiting.value.map { it.id })
        phone.approve(pending)
        phone.ended(Outcome.LATER, "one")
        phone.quiet()

        phone.arrives(phone.request(), commit("one", tree = TREE.replace('4', '5')))
        phone.seen()
        shown.next()

        val again = commit("one", time = 1_766_480_300)
        phone.arrives(phone.request(), again)
        phone.finish(again, WhichKey.BATCH, phone.seen())
        phone.ended(Outcome.RETRIED, "one")

        phone.arrives(phone.request(), commit("one", time = 1_766_480_600))
        phone.seen()
        assertEquals("one", shown.next().commit.subject)
    }

    @Test
    fun a_late_approval_runs_out_after_half_an_hour() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one"))
        phone.seen()
        phone.clock.skip(120_000)
        phone.approve(shown.next())
        phone.ended(Outcome.LATER, "one")
        phone.clock.skip(Inbox.KEPT_MS)
        phone.arrives(phone.request(), commit("one", time = 1_766_490_000))
        phone.seen()
        shown.next()
    }

    @Test
    fun a_new_try_takes_the_place_of_the_old_request() {
        val phone = Phone()
        phone.arrives(phone.request(), commit("one", time = 1_766_480_000))
        phone.seen()
        val first = shown.next()
        phone.clock.skip(120_000)
        phone.arrives(phone.request(), commit("one", time = 1_766_480_300))
        phone.seen()
        val second = shown.next()
        assertEquals(listOf(second.id), phone.inbox.waiting.value.map { it.id })
        assertNull(phone.inbox.pending(first.id))
        assertTrue("cancel" in shown.log)
    }

    @Test
    fun a_whole_rebase_is_signed_after_one_approval_and_nothing_else_is() {
        val phone = Phone()
        fun offer(step: Int) = Offer(BatchKind.REBASE, step, 5)
        var raw = commit("one")
        phone.arrives(phone.request(offer = offer(1)), raw)
        var seen = phone.seen()
        phone.approve(shown.next(), batch = true)
        var signature = phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "one")
        var parent = signedId(raw, keys.sign.public, signature)

        for (step in 2..3) {
            raw = commit("step $step", parent)
            phone.arrives(phone.request(offer = offer(step)), raw)
            seen = phone.seen()
            signature = phone.finish(raw, WhichKey.BATCH, seen)
            phone.ended(Outcome.BATCH, "step $step")
            parent = signedId(raw, keys.batch.public, signature)
        }
        assertEquals("only the first was asked about", 1, shown.log.count { it.startsWith("ask") })

        val risky = phone.request(offer = offer(4)).copy(secret = Flagged(".env", 1))
        phone.arrives(risky, commit("a secret", parent))
        phone.seen()
        assertEquals("a possible secret is asked about", "a secret", shown.next().commit.subject)

        // A commit on other work is asked about, whatever the PC claims it belongs to.
        phone.arrives(phone.request(offer = offer(4)), commit("elsewhere", "9".repeat(40)))
        phone.seen()
        val pending = shown.next()
        assertEquals("elsewhere", pending.commit.subject)

        scope.launch { phone.responder.deny(pending.id) }
        phone.next()
        until("the batch to end") { "batch over" in shown.log }
        phone.arrives(phone.request(offer = offer(4)), commit("on top", parent))
        phone.seen()
        assertEquals("on top", shown.next().commit.subject)
    }

    @Test
    fun nothing_is_signed_without_asking_once_the_rebase_is_over() {
        val phone = Phone()
        fun offer(step: Int) = Offer(BatchKind.REBASE, step, 3)
        val first = commit("step 1")
        phone.arrives(phone.request(offer = offer(1)), first)
        var seen = phone.seen()
        phone.approve(shown.next(), batch = true)
        var parent = signedId(first, keys.sign.public, phone.finish(first, WhichKey.SIGN, seen))
        phone.ended(Outcome.APPROVED, "step 1")

        val aside = commit("aside", parent)
        phone.arrives(phone.request(), aside)
        phone.seen()
        val pending = shown.next()
        assertEquals("aside", pending.commit.subject)

        for (step in 2..3) {
            val raw = commit("step $step", parent)
            phone.arrives(phone.request(offer = offer(step)), raw)
            seen = phone.seen()
            parent = signedId(raw, keys.batch.public, phone.finish(raw, WhichKey.BATCH, seen))
            phone.ended(Outcome.BATCH, "step $step")
        }
        assertTrue("the last step ends the batch", "batch over" in shown.log)
        for (request in listOf(phone.request(), phone.request(offer = offer(3)))) {
            phone.arrives(request, commit("one more", parent))
            phone.seen()
            assertEquals("one more", shown.next().commit.subject)
        }
    }

    @Test
    fun a_batch_asks_again_when_the_phone_has_been_locked_too_long() {
        val phone = Phone()
        val raw = commit("one")
        phone.arrives(phone.request(offer = Offer(BatchKind.REBASE, 1, 3)), raw)
        val seen = phone.seen()
        phone.approve(shown.next(), batch = true)
        val signature = phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "one")
        keys.unlocked = false
        phone.arrives(phone.request(), commit("two", signedId(raw, keys.sign.public, signature)))
        phone.seen()
        assertEquals("two", shown.next().commit.subject)
    }

    @Test
    fun a_run_of_commits_ends_when_nothing_has_asked_for_a_while() {
        val phone = Phone()
        val raw = commit("one")
        phone.arrives(phone.request(offer = Offer(BatchKind.RUN, 0, Batch.RUN_LIMIT)), raw)
        val seen = phone.seen()
        phone.approve(shown.next(), batch = true)
        val signature = phone.finish(raw, WhichKey.SIGN, seen)
        phone.ended(Outcome.APPROVED, "one")
        phone.clock.skip(31_000)
        phone.responder.sweep()
        assertTrue("batch over" in shown.log)
        phone.arrives(phone.request(), commit("two", signedId(raw, keys.sign.public, signature)))
        phone.seen()
        shown.next()
    }

    @Test
    fun a_test_always_asks_and_leaves_nothing_behind() {
        val phone = Phone()
        phone.arrives(phone.request(test = true), commit("test"))
        phone.seen()
        val pending = shown.next()
        phone.clock.skip(120_000)
        phone.responder.sweep()
        assertTrue(phone.inbox.waiting.value.isEmpty())
        runBlocking { assertNull(phone.responder.approve(pending.id, ByteArray(64))) }
        phone.arrives(phone.request(test = true), commit("test"))
        phone.seen()
        shown.next()
    }

    @Test
    fun a_pc_that_unlinks_is_let_go() = runBlocking<Unit> {
        val phone = Phone()
        phone.responder.receive("one", phone.seal(ToPhone.Unlinked))
        assertEquals("one", dropped?.id)
    }

    @Test
    fun the_first_message_settles_a_new_link() = runBlocking<Unit> {
        val phone = Phone()
        phone.links.change("one") { it.copy(confirmed = false, pc = "?") }
        phone.responder.receive("one", phone.seal(ToPhone.Linked("DESKTOP", listOf(relay.url))))
        assertEquals(true to "DESKTOP", LinkStore(File(folder.root, "links.json")).get("one")?.let { it.confirmed to it.pc })
    }
}
