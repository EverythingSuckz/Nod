package rocks.wrench.nod.ui

import android.os.Bundle
import androidx.fragment.app.FragmentActivity
import kotlinx.coroutines.launch
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.push.Notifier

private const val FOCUS_WAIT_MS = 1_500L

// A see-through screen that only asks for the fingerprint.
class ConfirmActivity : FragmentActivity() {
    // The system closes a fingerprint sheet whose app is not in front yet, so it waits for the focus.
    private var ask: (() -> Unit)? = null

    private fun askNow() {
        ask?.invoke()
        ask = null
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) askNow()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setShowWhenLocked(true)
        val app = application as NodApplication
        val requestId = intent.getStringExtra(Notifier.EXTRA_REQUEST_ID)
        val pending = requestId?.let(app.inbox::pending)
        if (requestId == null || pending == null) {
            requestId?.let(app.notifier::cancel)
            finish()
            return
        }
        if (savedInstanceState != null) return
        val batch = pending.request.offer?.makesSense == true && intent.getBooleanExtra(Notifier.EXTRA_BATCH, false)
        ask = {
            signCommit(pending, batch) { signature ->
                if (signature != null) app.scope.launch { app.responder.approve(requestId, signature, batch) }
                finish()
            }
        }
        // In case the focus never comes, ask anyway rather than leave nothing on screen.
        window.decorView.postDelayed(::askNow, FOCUS_WAIT_MS)
    }
}
