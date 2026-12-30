package rocks.wrench.nod.ui

import android.app.KeyguardManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.fragment.app.FragmentActivity
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.push.Notifier
import rocks.wrench.nod.ui.theme.NodTheme

class PromptActivity : FragmentActivity() {
    private val requestId = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setShowWhenLocked(true)
        setTurnScreenOn(true)
        enableEdgeToEdge()
        val app = application as NodApplication
        requestId.value = intent.getStringExtra(Notifier.EXTRA_REQUEST_ID)
        setContent {
            NodTheme {
                val waiting by app.inbox.waiting.collectAsState()
                val pending = waiting.firstOrNull { it.id == requestId.value } ?: waiting.firstOrNull { !it.late(app.clock.now()) }
                val answering by app.inbox.answering.collectAsState()
                val undelivered by app.responder.undelivered.collectAsState()
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
                    if (pending == null) {
                        LaunchedEffect(Unit) { finish() }
                    } else {
                        Box(Modifier.fillMaxSize().systemBarsPadding().imePadding().padding(16.dp), contentAlignment = Alignment.Center) {
                            val id = pending.id
                            LaunchedEffect(id) { if (app.askAtOnce(id)) answer(pending, true) }
                            PromptCard(
                                pending = pending,
                                busy = id in answering,
                                onApprove = { batch -> answer(pending, true, batch) },
                                onDeny = { why -> if (why == null) answer(pending, false) else unlocked { answer(pending, false, why = why) } },
                                onLapse = { app.responder.lapse(id) },
                                undelivered = id in undelivered,
                                onHide = {
                                    app.notifier.leave(pending)
                                    finish()
                                },
                            )
                        }
                    }
                }
            }
        }
    }

    // Anyone holding the phone can say no. Words are the owner's, and a program acts on them.
    private fun unlocked(then: () -> Unit) {
        val guard = getSystemService(KeyguardManager::class.java)
        if (!guard.isKeyguardLocked) return then()
        guard.requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = then()
        })
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requestId.value = intent.getStringExtra(Notifier.EXTRA_REQUEST_ID)
    }
}
