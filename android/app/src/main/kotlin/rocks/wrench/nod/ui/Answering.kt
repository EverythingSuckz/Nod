package rocks.wrench.nod.ui

import android.content.Intent
import android.widget.Toast
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import rocks.wrench.nod.MainActivity
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.protocol.SshSig
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.store.PhoneKeys

fun FragmentActivity.signCommit(pending: Pending, batch: Boolean, onSigned: (ByteArray?) -> Unit) {
    val app = application as NodApplication
    lifecycleScope.launch {
        val signature = when (val begun = PhoneKeys.begin()) {
            is PhoneKeys.Begun.Ready -> begun.signature
            PhoneKeys.Begun.Lost -> {
                app.signingKeyLost.value = true
                if (this@signCommit !is MainActivity) {
                    startActivity(Intent(this@signCommit, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
                return@launch onSigned(null)
            }
            PhoneKeys.Begun.Failed -> {
                Toast.makeText(this@signCommit, "The signing key could not be used. Try again.", Toast.LENGTH_LONG).show()
                return@launch onSigned(null)
            }
        }
        val title = Format.confirmTitle(pending.request.offer, batch)
        val message = SshSig.toSign(pending.commit.raw)
        Fingerprint.sign(this@signCommit, app.settings.allowScreenLock.first(), title, Format.title(pending), signature, message) {
            if (it != null && batch) app.approvingAll(pending.id)
            onSigned(it)
        }
    }
}

// If the system's check is cancelled or fails, nothing is sent and the request stays.
fun FragmentActivity.answer(pending: Pending, approve: Boolean, batch: Boolean = false, why: String? = null) {
    val app = application as NodApplication
    if (!approve) {
        app.scope.launch { app.responder.deny(pending.id, why) }
        return
    }
    val whole = batch && pending.request.offer?.makesSense == true
    signCommit(pending, whole) { signature ->
        if (signature != null) app.scope.launch { app.responder.approve(pending.id, signature, whole) }
    }
}

fun FragmentActivity.confirmThen(title: String, action: () -> Unit) {
    val app = application as NodApplication
    lifecycleScope.launch {
        val allowScreenLock = app.settings.allowScreenLock.first()
        if (Fingerprint.available(this@confirmThen, allowScreenLock)) {
            Fingerprint.confirm(this@confirmThen, allowScreenLock, title, null) { if (it) action() }
        } else {
            action()
        }
    }
}
