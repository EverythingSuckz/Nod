package rocks.wrench.nod.requests

import java.io.File
import java.io.IOException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import rocks.wrench.nod.Clock
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.FileChange
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.SshSig
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.b64
import rocks.wrench.nod.protocol.unb64
import rocks.wrench.nod.seconds
import rocks.wrench.nod.store.readAs
import rocks.wrench.nod.store.writeAs

class Pending(
    val link: String,
    val request: ToPhone.Request,
    val commit: GitObject,
    val arrivedAt: Long,
    whole: ToPhone.Whole? = null,
) {
    val id: String = request.id.text

    val files: List<FileChange> = whole?.changes?.takeIf { it.isNotEmpty() } ?: request.changes

    // Less the time the request took to get here, which a phone whose clock is off cannot tell.
    val expiresAt: Long = run {
        val spent = (arrivedAt / 1000 - request.at).takeIf { it in 0 until request.ttl } ?: 0
        arrivedAt + (request.ttl - spent) * 1000
    }

    val keptUntil: Long = if (request.test) expiresAt else maxOf(expiresAt, arrivedAt + Inbox.KEPT_MS)

    fun late(now: Long) = now >= expiresAt
}

// What a PC still waits for comes before what can only be approved for the next try.
fun List<Pending>.liveFirst(now: Long): List<Pending> = sortedBy { it.late(now) }

enum class Allowed { BATCH, LATER }

@Serializable
data class Journal(
    val waiting: List<Kept> = emptyList(),
    val seen: List<String> = emptyList(),
    val later: List<Later> = emptyList(),
    val batches: Map<String, Batch> = emptyMap(),
) {
    @Serializable
    data class Kept(val link: String, val sealed: String, val whole: String? = null, val arrivedAt: Long)

    @Serializable
    data class Later(val link: String, val content: String, val until: Long)
}

class Inbox(private val clock: Clock, private val file: File? = null) {
    companion object {
        const val KEPT_MS = 30 * 60_000L
        private const val REMEMBERED = 200
    }

    private class Held(val pending: Pending, val kept: Journal.Kept)

    private val seen = LinkedHashSet<String>()
    private val held = LinkedHashMap<String, Held>()
    private val claimed = HashSet<String>()
    private val later = mutableListOf<Journal.Later>()
    private val shown = MutableStateFlow<List<Pending>>(emptyList())
    private val busy = MutableStateFlow<Set<String>>(emptySet())
    private val open = MutableStateFlow<Map<String, Batch>>(emptyMap())

    val waiting: StateFlow<List<Pending>> = shown

    val answering: StateFlow<Set<String>> = busy

    val batches: StateFlow<Map<String, Batch>> = open

    private fun publish() {
        shown.value = held.values.map { it.pending }
        busy.value = claimed.toSet()
        val journal = Journal(held.values.map { it.kept }, seen.toList(), later.toList(), open.value)
        try {
            file?.writeAs(Journal.serializer(), journal)
        } catch (_: IOException) {
            // What cannot be saved still works for as long as the app stays open.
        }
    }

    @Synchronized
    fun restore(unseal: (link: String, sealed: ByteArray) -> Pair<ToPhone, ByteArray>?) {
        val journal = file?.readAs(Journal.serializer()) ?: return
        val now = clock.now()
        seen.addAll(journal.seen.takeLast(REMEMBERED))
        later.addAll(journal.later.filter { now < it.until && it.until <= now + KEPT_MS })
        open.value = journal.batches.filterValues { it.alive(clock.seconds()) }
        for (kept in journal.waiting) {
            val pending = try {
                val (message, attached) = unseal(kept.link, unb64(kept.sealed)) ?: continue
                val request = message as? ToPhone.Request ?: continue
                val (whole, long) = kept.whole?.let { unseal(kept.link, unb64(it)) } ?: (null to attached)
                Pending(kept.link, request, GitObject.parse(if (request.big) long else attached), kept.arrivedAt, whole as? ToPhone.Whole)
            } catch (_: Malformed) {
                continue
            }
            // An arrival in the future means the clock was moved back; do not trust it.
            if (now < pending.keptUntil && kept.arrivedAt <= now) held[pending.id] = Held(pending, kept)
        }
        publish()
    }

    @Synchronized
    fun isNew(id: String): Boolean {
        if (!seen.add(id)) return false
        if (seen.size > REMEMBERED) seen.remove(seen.first())
        publish()
        return true
    }

    @Synchronized
    fun hold(pending: Pending, sealed: ByteArray, whole: ByteArray? = null): List<Pending> {
        val old = held.values.map { it.pending }.filter {
            it.link == pending.link && it.commit.contentKey == pending.commit.contentKey && it.id !in claimed
        }
        old.forEach { held.remove(it.id) }
        held[pending.id] = Held(pending, Journal.Kept(pending.link, b64(sealed), whole?.let(::b64), pending.arrivedAt))
        publish()
        return old
    }

    // Every file, for a request whose push had no room for them all.
    @Synchronized
    fun complete(id: String, whole: ToPhone.Whole, sealed: ByteArray) {
        val old = held[id] ?: return
        val pending = with(old.pending) { Pending(link, request, commit, arrivedAt, whole) }
        held[id] = Held(pending, old.kept.copy(whole = b64(sealed)))
        publish()
    }

    // Only the commit itself decides. One that may hold a secret is never part of a batch.
    @Synchronized
    fun allowed(pending: Pending): Allowed? = when {
        pending.request.test -> null
        pending.request.secret == null &&
            open.value[pending.link]?.let { it.goesOnWith(pending.request.offer) && it.allows(pending.commit, clock.seconds()) } == true ->
            Allowed.BATCH
        later.any { it.link == pending.link && it.content == pending.commit.contentKey && clock.now() < it.until } -> Allowed.LATER
        else -> null
    }

    // Counts a signature made without asking against what allowed it. Call before it is sent.
    @Synchronized
    fun use(pending: Pending, allowed: Allowed, key: ByteArray, signature: ByteArray) {
        when (allowed) {
            Allowed.LATER -> later.removeAll { it.link == pending.link && it.content == pending.commit.contentKey }
            Allowed.BATCH -> open.value[pending.link]?.let {
                open.value =
                    if (pending.request.offer?.isLast == true) {
                        open.value - pending.link
                    } else {
                        open.value + (pending.link to it.signed(pending.commit, signedId(pending, key, signature), clock.seconds()))
                    }
            }
        }
        publish()
    }

    private fun signedId(pending: Pending, key: ByteArray, signature: ByteArray) =
        pending.commit.signedId(SshSig.armored(key, signature))

    @Synchronized
    fun openBatch(pending: Pending, key: ByteArray, signature: ByteArray) {
        val offer = pending.request.offer?.takeIf { it.makesSense } ?: return
        open.value += pending.link to Batch.open(offer, pending.commit, signedId(pending, key, signature), clock.seconds())
        publish()
    }

    @Synchronized
    fun endBatch(link: String): Boolean {
        if (link !in open.value) return false
        open.value -= link
        publish()
        return true
    }

    @Synchronized
    fun allowLater(pending: Pending) {
        val now = clock.now()
        later.removeAll { it.until <= now || (it.link == pending.link && it.content == pending.commit.contentKey) }
        later += Journal.Later(pending.link, pending.commit.contentKey, now + KEPT_MS)
        publish()
    }

    @Synchronized
    fun pending(id: String): Pending? = held[id]?.pending?.takeIf { clock.now() < it.keptUntil }

    // Null if it is gone or already claimed, so one request is never answered twice.
    @Synchronized
    fun claim(id: String): Pending? {
        val pending = pending(id) ?: return null
        if (!claimed.add(id)) return null
        publish()
        return pending
    }

    @Synchronized
    fun release(id: String) {
        if (claimed.remove(id)) publish()
    }

    @Synchronized
    fun done(id: String): Pending? {
        claimed.remove(id)
        val pending = held.remove(id)?.pending
        publish()
        return pending
    }

    @Synchronized
    fun dropOld(): List<Pending> {
        val now = clock.now()
        val old = held.values.map { it.pending }.filter { it.keptUntil <= now && it.id !in claimed }
        old.forEach { held.remove(it.id) }
        val ended = open.value.filterValues { !it.alive(clock.seconds()) }.keys
        if (old.isNotEmpty() || ended.isNotEmpty()) {
            open.value -= ended
            publish()
        }
        return old
    }

    @Synchronized
    fun forget(link: String): List<Pending> {
        val gone = held.values.map { it.pending }.filter { it.link == link }
        gone.forEach {
            held.remove(it.id)
            claimed.remove(it.id)
        }
        later.removeAll { it.link == link }
        open.value -= link
        publish()
        return gone
    }
}
