package rocks.wrench.nod.push

import android.content.Context
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.UnifiedPush
import rocks.wrench.nod.linking.LinkFailed
import rocks.wrench.nod.linking.LinkFailure
import rocks.wrench.nod.linking.PushAddresses
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.b64
import rocks.wrench.nod.store.Link

// Straight from Google where the phone has its services, else from a UnifiedPush app.
class PushAddressBook(private val context: Context) : PushAddresses {
    private companion object {
        const val WAIT_MS = 20_000L
    }

    private val coming = ConcurrentHashMap<String, CompletableDeferred<Push>>()

    private fun choose(): Boolean {
        val there = UnifiedPush.getDistributors(context)
        if (UnifiedPush.getSavedDistributor(context) in there) return true
        val best = there.firstOrNull { it == context.packageName } ?: there.firstOrNull() ?: return false
        UnifiedPush.saveDistributor(context, best)
        return true
    }

    override suspend fun register(id: String, pc: String, sender: ByteArray): Push {
        if (!choose()) throw LinkFailed(LinkFailure.NO_PUSH_SERVICE)
        val push = CompletableDeferred<Push>()
        coming[id] = push
        try {
            UnifiedPush.register(context, id, pc, b64(sender))
            return withTimeoutOrNull(WAIT_MS) { push.await() } ?: throw LinkFailed(LinkFailure.PUSH_FAILED)
        } finally {
            coming.remove(id)
        }
    }

    fun renew(link: Link) {
        if (choose()) UnifiedPush.register(context, link.id, link.pc, b64(link.sender.raw))
    }

    override fun unregister(id: String) = UnifiedPush.unregister(context, id)

    fun given(id: String, push: Push): Boolean = coming[id]?.complete(push) ?: false

    fun refused(id: String, why: FailedReason) {
        val reason = if (why == FailedReason.ACTION_REQUIRED) LinkFailure.NO_PUSH_SERVICE else LinkFailure.PUSH_FAILED
        coming[id]?.completeExceptionally(LinkFailed(reason))
    }
}
