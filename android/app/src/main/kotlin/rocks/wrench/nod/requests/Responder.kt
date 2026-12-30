package rocks.wrench.nod.requests

import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import rocks.wrench.nod.Clock
import rocks.wrench.nod.net.Line
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.net.PushSender
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.How
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.SshSig
import rocks.wrench.nod.protocol.ToPc
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.WhichKey
import rocks.wrench.nod.protocol.shortName
import rocks.wrench.nod.protocol.visible
import rocks.wrench.nod.seconds
import rocks.wrench.nod.store.History
import rocks.wrench.nod.store.HistoryEntry
import rocks.wrench.nod.store.Keyring
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.LinkStore
import rocks.wrench.nod.store.Outcome

interface Shows {
    suspend fun ask(pending: Pending, note: String? = null)

    fun late(pending: Pending)

    fun outcome(pending: Pending, outcome: String)

    fun batch(link: Link, batch: Batch?)

    fun cancel(id: String)

    fun unlinked(pc: String)

    fun unreadable(link: Link, why: String)
}

// SENT: the PC said it has the answer. UNCONFIRMED: it was handed over and the PC said nothing.
// OVER: the request ended some other way first. FAILED: nobody took it.
enum class Delivery { SENT, UNCONFIRMED, OVER, FAILED }

class Responder(
    private val clock: Clock,
    private val scope: CoroutineScope,
    private val links: LinkStore,
    private val inbox: Inbox,
    private val keys: Keyring,
    private val lines: Lines,
    private val pushes: PushSender,
    private val shows: Shows,
    private val history: History,
    private val dropLink: (Link) -> Unit,
) {
    companion object {
        const val TRY_MS = 20_000L

        // Longer than a PC needs to notice a dead connection and make a new one.
        const val CONFIRM_MS = 15_000L
        private const val LINGER_MS = 5_000L
        private const val WHOLE_MS = 15_000L

        // Relays keep nothing and the PC may still be connecting, so the phone repeats itself.
        private const val AGAIN_MS = 2_000L
        private const val LIST_TRIES = 5
        private const val BODY_KEPT = 4_000
        private const val LOOK_MS = 50L
        private const val REMEMBERED = 50
        private val NONE = ByteArray(0)
    }

    private class Fetched(val message: ToPhone.Whole, val commit: ByteArray, val sealed: ByteArray)

    val outcomes = MutableStateFlow<Map<String, String>>(emptyMap())

    val undelivered = MutableStateFlow<Set<String>>(emptySet())

    val recorded = MutableStateFlow(0)

    private val ended = MutableStateFlow<Map<String, How>>(emptyMap())
    private val whole = ConcurrentHashMap<String, CompletableDeferred<Fetched>>()
    private val lapsed = ConcurrentHashMap.newKeySet<String>()

    private fun <V> Map<String, V>.andLast(entry: Pair<String, V>) =
        (this - entry.first + entry).entries.toList().takeLast(REMEMBERED).associate { it.toPair() }

    private fun relays(link: Link, request: ToPhone.Request?): List<String> {
        val given = request?.relays.orEmpty().mapNotNull {
            try {
                Nostr.relayAddress(it)
            } catch (_: Malformed) {
                null
            }
        }
        if (given.isEmpty() || given == link.relays) return link.relays
        links.change(link.id) { it.copy(relays = given) }
        return given
    }

    private fun record(pending: Pending, outcome: String, signedId: String? = null, why: String? = null) {
        val request = pending.request
        history.add(
            HistoryEntry(
                at = clock.now(),
                outcome = outcome,
                pcName = links.get(pending.link)?.pc ?: visible(request.pc),
                subject = visible(pending.commit.subject),
                repo = request.repo?.let(::visible),
                branch = request.branch?.let(::visible),
                body = visible(pending.commit.body.take(BODY_KEPT)).ifEmpty { null },
                author = visible(pending.commit.author.name),
                program = request.by?.let(::visible),
                files = pending.files.map { it.copy(path = visible(it.path)) },
                changed = request.changed,
                commit = signedId,
                why = why?.let(::visible),
            ),
        )
        recorded.update { it + 1 }
    }

    private fun finish(answered: Pending, outcome: String, signedId: String? = null, why: String? = null) {
        // Before the request leaves the inbox, so whoever is showing it sees the two together.
        outcomes.update { it.andLast(answered.id to outcome) }
        // The rest of its files may have come while it was being answered.
        val pending = inbox.done(answered.id) ?: answered
        undelivered.update { it - pending.id }
        lapsed.remove(pending.id)
        record(pending, outcome, signedId, why)
        shows.outcome(pending, outcome)
        linger(pending.link)
    }

    private fun linger(link: String) {
        val known = links.get(link) ?: return
        val batch = inbox.batches.value[link]?.expiresAt?.times(1000) ?: 0
        val waiting = inbox.waiting.value.filter { it.link == link }.maxOfOrNull { it.expiresAt } ?: 0
        lines.keepUntil(known.id, maxOf(clock.now() + LINGER_MS, batch, waiting))
    }

    suspend fun receive(linkId: String, sealed: ByteArray) {
        sweep()
        val link = links.get(linkId) ?: return
        val key = keys.link(linkId) ?: return
        val (message, attached) = try {
            Messages.openFromPc(key, link.key.raw, sealed)
        } catch (_: Malformed) {
            return
        }
        // A PC writes only once its owner accepted this phone, so its first message settles the link.
        if (!link.confirmed && message !is ToPhone.Unlinked) links.change(linkId) { it.copy(confirmed = true) }
        when (message) {
            is ToPhone.Linked -> links.change(linkId) { it.copy(pc = shortName(message.pc)) }
            is ToPhone.Request -> request(link, message, attached, sealed)
            is ToPhone.Whole -> whole[message.id.text]?.complete(Fetched(message, attached, sealed)) ?: inbox.complete(message.id.text, message, sealed)
            is ToPhone.Done -> over(message)
            ToPhone.Unlinked -> {
                dropLink(link)
                // Linking a PC again ends the old link, which is not news.
                if (links.links.value.none { it.confirmed && it.pc == link.pc }) shows.unlinked(link.pc)
            }
        }
    }

    private suspend fun request(link: Link, request: ToPhone.Request, attached: ByteArray, sealed: ByteArray) {
        val id = request.id.text
        if (!request.isCurrent(clock.seconds()) || !inbox.isNew(id) || id in ended.value) return
        val arrivedAt = clock.now()
        val line = lines.open(link.id, relays(link, request), arrivedAt + request.ttl * 1000)
        val long = if (request.big) {
            fetch(link, request, line) ?: return shows.unreadable(link, "The commit was too long to arrive.")
        } else {
            val seen = ToPc.Seen(request.id, Bytes(line.listen), want = request.isCut)
            say(link, request, line, seen)
            scope.launch {
                for (turn in 1..LIST_TRIES) {
                    delay(AGAIN_MS)
                    val held = inbox.pending(id) ?: break
                    val want = request.isCut && held.files.size == request.files.size
                    if (turn > 1 && !want) break
                    say(link, request, line, seen.copy(want = want))
                }
            }
            null
        }
        val commit = try {
            GitObject.parse(long?.commit ?: attached)
        } catch (e: Malformed) {
            return shows.unreadable(link, "It could not be read: ${e.message}.")
        }
        val pending = Pending(link.id, request, commit, arrivedAt, long?.message)
        for (old in inbox.hold(pending, sealed, long?.sealed)) {
            lapsed.remove(old.id)
            shows.cancel(old.id)
        }
        scope.launch {
            delay(pending.expiresAt - clock.now())
            lapse(id)
        }
        if (!signWithoutAsking(link, pending)) shows.ask(pending)
    }

    private fun say(link: Link, request: ToPhone.Request, line: Line, message: ToPc, attached: ByteArray = NONE): Pair<ByteArray, Nostr.Event>? {
        val key = keys.link(link.id) ?: return null
        val sealed = Messages.sealToPc(key, link.key.raw, message, attached)
        val event = Nostr.toAddress(request.reply.raw, sealed, clock.seconds())
        line.publish(event)
        return sealed to event
    }

    private suspend fun fetch(link: Link, request: ToPhone.Request, line: Line): Fetched? {
        val coming = CompletableDeferred<Fetched>()
        whole[request.id.text] = coming
        try {
            return withTimeoutOrNull(WHOLE_MS) {
                while (coming.isActive) {
                    say(link, request, line, ToPc.Seen(request.id, Bytes(line.listen), want = true))
                    withTimeoutOrNull(AGAIN_MS) { coming.join() }
                }
                coming.await()
            }
        } finally {
            whole.remove(request.id.text)
        }
    }

    private suspend fun signWithoutAsking(link: Link, pending: Pending): Boolean {
        val allowed = inbox.allowed(pending) ?: return false
        val point = keys.points()?.batch ?: return false
        val signature = keys.signBatch(SshSig.toSign(pending.commit.raw)) ?: return false
        if (inbox.claim(pending.id) == null) return false
        inbox.use(pending, allowed, point, signature)
        if (allowed == Allowed.BATCH) shows.batch(link, inbox.batches.value[link.id])
        val answer = ToPc.Answer(pending.request.id, yes = true, key = WhichKey.BATCH)
        return when (deliver(link, pending, answer, signature)) {
            Delivery.FAILED -> {
                inbox.release(pending.id)
                false
            }
            Delivery.OVER -> true.also { finish(pending, elsewhere(pending)) }
            else -> true.also {
                finish(pending, if (allowed == Allowed.BATCH) Outcome.BATCH else Outcome.RETRIED, signedId(pending, point, signature))
            }
        }
    }

    private fun signedId(pending: Pending, point: ByteArray?, signature: ByteArray) =
        point?.let { pending.commit.signedId(SshSig.armored(it, signature)) }

    private fun elsewhere(pending: Pending): String = when (ended.value[pending.id]) {
        How.DENIED -> Outcome.DENIED_ELSEWHERE
        How.ELSEWHERE -> Outcome.ELSEWHERE
        else -> Outcome.STOPPED
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    private suspend fun deliver(link: Link, pending: Pending, answer: ToPc.Answer, signature: ByteArray = NONE): Delivery {
        val request = pending.request
        val started = clock.now()
        val line = lines.open(link.id, relays(link, request), started + TRY_MS)
        val (sealed, first) = say(link, request, line, answer, signature) ?: return Delivery.FAILED
        val said = mutableListOf(first)
        var saidAt = started
        val pushed = scope.async { request.moz?.let { pushes.send(it, sealed, TRY_MS / 1000) } ?: false }
        var takenAt = 0L
        while (true) {
            ended.value[pending.id]?.let { return if (it == How.RECEIVED) Delivery.SENT else Delivery.OVER }
            val now = clock.now()
            if (now - saidAt >= AGAIN_MS) {
                say(link, request, line, answer, signature)?.let { said += it.second }
                saidAt = now
            }
            if (takenAt == 0L && (said.any(line::took) || (pushed.isCompleted && pushed.getCompleted()))) takenAt = now
            if (takenAt != 0L && now - takenAt >= CONFIRM_MS) return Delivery.UNCONFIRMED
            if (now - started >= TRY_MS) return if (takenAt != 0L) Delivery.UNCONFIRMED else Delivery.FAILED
            delay(LOOK_MS)
        }
    }

    private fun claim(id: String): Pending? {
        val pending = inbox.claim(id)
        if (pending == null && inbox.pending(id) == null) shows.cancel(id)
        undelivered.update { it - id }
        return pending
    }

    // Null means there was nothing to answer: it is gone, or another tap is answering it.
    suspend fun approve(id: String, signature: ByteArray, batch: Boolean = false): Delivery? {
        val pending = claim(id) ?: return null
        val link = links.get(pending.link) ?: return null
        if (pending.late(clock.now())) return approveLate(pending)
        val point = keys.points()?.sign
        val whole = batch && point != null && pending.request.offer?.makesSense == true
        if (whole) {
            inbox.openBatch(pending, point, signature)
            inbox.batches.value[link.id]?.let { shows.batch(link, it) }
        }
        val answer = ToPc.Answer(pending.request.id, yes = true, key = WhichKey.SIGN, batch = whole)
        val delivery = deliver(link, pending, answer, signature)
        if (whole && (delivery == Delivery.OVER || delivery == Delivery.FAILED)) stopBatch(link.id)
        when (delivery) {
            Delivery.SENT -> finish(pending, Outcome.APPROVED, signedId(pending, point, signature))
            Delivery.OVER -> finish(pending, elsewhere(pending))
            Delivery.UNCONFIRMED -> {
                if (!pending.request.test) inbox.allowLater(pending)
                finish(pending, Outcome.UNCONFIRMED)
            }
            Delivery.FAILED -> if (pending.late(clock.now())) return approveLate(pending) else tryAgain(pending)
        }
        return delivery
    }

    private fun approveLate(pending: Pending): Delivery {
        if (!pending.request.test) inbox.allowLater(pending)
        finish(pending, if (pending.request.test) Outcome.EXPIRED else Outcome.LATER)
        return Delivery.UNCONFIRMED
    }

    // The reason goes to whoever asked, so there is nobody to read it once the PC stopped waiting.
    suspend fun deny(id: String, why: String? = null): Delivery? {
        val pending = claim(id) ?: return null
        val link = links.get(pending.link) ?: return null
        stopBatch(link.id)
        if (pending.late(clock.now())) {
            finish(pending, Outcome.DENIED)
            return Delivery.SENT
        }
        val delivery = deliver(link, pending, ToPc.Answer(pending.request.id, yes = false, key = WhichKey.SIGN, why = why))
        when {
            delivery == Delivery.OVER -> finish(pending, elsewhere(pending))
            delivery != Delivery.FAILED -> finish(pending, Outcome.DENIED, why = why)
            pending.late(clock.now()) -> finish(pending, Outcome.DENIED)
            else -> tryAgain(pending)
        }
        return delivery
    }

    private suspend fun tryAgain(pending: Pending) {
        inbox.release(pending.id)
        undelivered.update { it + pending.id }
        shows.ask(pending, note = "Could not reach the PC. Try again.")
    }

    private fun over(done: ToPhone.Done) {
        val id = done.id.text
        ended.update { it.andLast(id to done.how) }
        // One being answered right now is settled by whoever is sending the answer.
        if (id in inbox.answering.value) return
        val pending = inbox.pending(id) ?: return
        finish(pending, elsewhere(pending))
    }

    fun stopBatch(linkId: String) {
        if (!inbox.endBatch(linkId)) return
        links.get(linkId)?.let { shows.batch(it, null) }
        linger(linkId)
    }

    fun lapse(id: String) {
        val pending = inbox.pending(id) ?: return sweep()
        if (id in inbox.answering.value || !pending.late(clock.now()) || !lapsed.add(id)) return
        shows.late(pending)
    }

    fun sweep() {
        val before = inbox.batches.value.keys
        for (pending in inbox.dropOld()) {
            undelivered.update { it - pending.id }
            lapsed.remove(pending.id)
            record(pending, Outcome.EXPIRED)
            shows.cancel(pending.id)
        }
        for (id in before - inbox.batches.value.keys) links.get(id)?.let { shows.batch(it, null) }
    }
}
