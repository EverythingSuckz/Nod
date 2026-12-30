package rocks.wrench.nod.linking

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import rocks.wrench.nod.Clock
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Hello
import rocks.wrench.nod.protocol.Invite
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.Schnorr
import rocks.wrench.nod.protocol.b64
import rocks.wrench.nod.protocol.hex
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.protocol.shortName
import rocks.wrench.nod.seconds
import rocks.wrench.nod.store.Keyring
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.LinkStore
import rocks.wrench.nod.store.NoScreenLock

sealed interface LinkState {
    data object Idle : LinkState

    data object Connecting : LinkState

    data class Comparing(val code: String, val pc: String) : LinkState

    data class Linked(val pc: String) : LinkState

    data class Failed(val reason: LinkFailure) : LinkState
}

enum class LinkFailure { NOT_NOD, OTHER_VERSION, NO_SCREEN_LOCK, NO_PUSH_SERVICE, PUSH_FAILED, NO_RELAY, TIMED_OUT }

class LinkFailed(val reason: LinkFailure) : Exception()

interface PushAddresses {
    suspend fun register(id: String, pc: String, sender: ByteArray): Push

    fun unregister(id: String)
}

class Linking(
    private val clock: Clock,
    private val links: LinkStore,
    private val keys: Keyring,
    private val addresses: PushAddresses,
    private val lines: Lines,
    private val keeper: Keeper,
    private val phoneName: String,
) {
    companion object {
        const val RELAY_WAIT_MS = 15_000L

        const val ACCEPT_WAIT_MS = 5 * 60_000L
    }

    private val current = MutableStateFlow<LinkState>(LinkState.Idle)
    val state: StateFlow<LinkState> = current

    fun reset() {
        current.value = LinkState.Idle
    }

    suspend fun run(code: String) {
        current.value = LinkState.Connecting
        val invite = try {
            Invite.parse(code.trim())
        } catch (_: Malformed) {
            val older = code.startsWith("nod://")
            current.value = LinkState.Failed(if (older) LinkFailure.OTHER_VERSION else LinkFailure.NOT_NOD)
            return
        }
        val id = hex(randomBytes(8))
        var done = false
        try {
            val pc = link(id, invite)
            done = true
            current.value = LinkState.Linked(pc)
        } catch (e: LinkFailed) {
            current.value = LinkState.Failed(e.reason)
        } catch (_: NoScreenLock) {
            current.value = LinkState.Failed(LinkFailure.NO_SCREEN_LOCK)
        } finally {
            lines.close(id)
            if (!done) withContext(NonCancellable) { keeper.unlink(id) }
        }
    }

    private suspend fun link(id: String, invite: Invite): String {
        val signing = keys.signing()
        val key = keys.newLink(id)
        val secret = randomBytes(32)
        val mailbox = Schnorr.Key(secret)
        val push = addresses.register(id, invite.pc, invite.sender)
        links.put(
            Link(
                id = id,
                pc = invite.pc,
                key = Bytes(invite.key),
                sender = Bytes(invite.sender),
                relays = invite.relays,
                linkedAt = clock.now(),
                mailbox = keys.wrap(secret),
                push = push,
            ),
        )
        val hello = Hello(
            name = shortName(phoneName),
            key = b64(key.public),
            sign = b64(signing.sign),
            batch = b64(signing.batch),
            push = push,
            mailbox = hex(mailbox.public),
        )
        val event = Nostr.toAddress(invite.meeting, invite.answer(hello), clock.seconds())
        val line = lines.open(id, invite.relays, clock.now() + ACCEPT_WAIT_MS)
        line.publish(event)
        if (!line.waitTaken(event, RELAY_WAIT_MS)) throw LinkFailed(LinkFailure.NO_RELAY)
        current.value = LinkState.Comparing(invite.code(hello), invite.pc)
        val linked = withTimeoutOrNull(ACCEPT_WAIT_MS) {
            links.links.first { all -> all.any { it.id == id && it.confirmed } }.first { it.id == id }
        } ?: throw LinkFailed(LinkFailure.TIMED_OUT)
        return linked.pc
    }
}
