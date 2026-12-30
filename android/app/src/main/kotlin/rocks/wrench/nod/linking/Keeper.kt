package rocks.wrench.nod.linking

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import rocks.wrench.nod.Clock
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.protocol.Nostr
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.Schnorr
import rocks.wrench.nod.protocol.ToPc
import rocks.wrench.nod.requests.Inbox
import rocks.wrench.nod.seconds
import rocks.wrench.nod.store.Keyring
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.LinkStore

// A PC only listens while it asks, so news about a link is left on the relays, sealed.
class Keeper(
    private val clock: Clock,
    private val scope: CoroutineScope,
    private val links: LinkStore,
    private val inbox: Inbox,
    private val keys: Keyring,
    private val addresses: PushAddresses,
    private val lines: Lines,
    private val cancelled: (requestId: String) -> Unit,
) {
    private companion object {
        const val LEAVE_MS = 10_000L

        // Once one relay has it, the others get this long.
        const val OTHERS_MS = 2_000L
    }

    private val sending = Mutex()

    private suspend fun leave(link: Link, message: ToPc): Boolean {
        val key = keys.link(link.id) ?: return false
        val mailbox = Schnorr.Key(keys.unwrap(link.mailbox) ?: return false)
        val event = Nostr.kept(mailbox, Messages.sealToPc(key, link.key.raw, message), clock.seconds())
        val name = "card ${link.id}"
        val line = lines.open(name, link.relays, clock.now() + LEAVE_MS + OTHERS_MS)
        line.publish(event)
        val left = line.waitTaken(event, LEAVE_MS)
        if (left) delay(OTHERS_MS)
        lines.close(name)
        return left
    }

    fun onAddress(id: String, push: Push) {
        val link = links.get(id) ?: return
        if (link.push == push) return
        links.change(id) { it.copy(push = push, cardDue = true) }
        scope.launch { sendCards() }
    }

    suspend fun sendCards() = sending.withLock {
        for (link in links.links.value.filter { it.cardDue && it.confirmed }) {
            if (leave(link, ToPc.Card(clock.seconds(), link.push))) {
                links.change(link.id) { if (it.push == link.push) it.copy(cardDue = false) else it }
            }
        }
    }

    fun unlink(id: String) {
        val link = links.get(id)
        inbox.forget(id).forEach { cancelled(it.id) }
        lines.close(id)
        links.remove(id)
        addresses.unregister(id)
        if (link == null) return keys.deleteLink(id)
        scope.launch {
            leave(link, ToPc.Unlinked(clock.seconds()))
            keys.deleteLink(id)
        }
    }

    fun drop(link: Link) {
        inbox.forget(link.id).forEach { cancelled(it.id) }
        lines.close(link.id)
        links.remove(link.id)
        addresses.unregister(link.id)
        keys.deleteLink(link.id)
    }

    fun dropUnfinished() {
        val old = clock.now() - 2 * Linking.ACCEPT_WAIT_MS
        links.links.value.filter { !it.confirmed && it.linkedAt < old }.forEach { drop(it) }
    }
}
