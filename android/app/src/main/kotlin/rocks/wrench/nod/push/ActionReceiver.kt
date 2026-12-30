package rocks.wrench.nod.push

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import rocks.wrench.nod.NodApplication

// Approve always opens a screen: only the system's fingerprint check releases the key.
class ActionReceiver : BroadcastReceiver() {
    private companion object {
        // The system takes a dim view of a receiver that runs longer. The work itself goes on.
        const val HOLD_MS = 8_000L
    }

    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as NodApplication
        val id = intent.getStringExtra(Notifier.EXTRA_REQUEST_ID) ?: return
        val result = goAsync()
        val work = app.scope.launch {
            when (intent.action) {
                Notifier.ACTION_DENY -> app.responder.deny(id)
                Notifier.ACTION_LAPSE -> app.responder.lapse(id)
                Notifier.ACTION_STOP_BATCH -> app.responder.stopBatch(id)
            }
        }
        app.scope.launch {
            withTimeoutOrNull(HOLD_MS) { work.join() }
            result.finish()
        }
    }
}
