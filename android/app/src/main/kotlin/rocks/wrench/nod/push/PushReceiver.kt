package rocks.wrench.nod.push

import kotlinx.coroutines.launch
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.unb64

class PushReceiver : PushService() {
    private val app get() = applicationContext as NodApplication

    override fun onMessage(message: PushMessage, instance: String) {
        if (message.decrypted) app.heard(instance, message.content)
    }

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet ?: return
        val push = try {
            Push(endpoint.url, Bytes(unb64(keys.pubKey)), Bytes(unb64(keys.auth))).also { it.check() }
        } catch (_: Malformed) {
            return app.addresses.refused(instance, FailedReason.INTERNAL_ERROR)
        }
        if (!app.addresses.given(instance, push)) app.keeper.onAddress(instance, push)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) = app.addresses.refused(instance, reason)

    override fun onUnregistered(instance: String) {
        val link = app.links.get(instance) ?: return
        app.scope.launch { app.addresses.renew(link) }
    }
}
