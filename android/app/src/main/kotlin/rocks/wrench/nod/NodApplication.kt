package rocks.wrench.nod

import android.app.Application
import android.os.PowerManager
import java.io.File
import java.util.Collections
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import rocks.wrench.nod.linking.Keeper
import rocks.wrench.nod.linking.Linking
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.net.PushSender
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.push.Notifier
import rocks.wrench.nod.push.PushAddressBook
import rocks.wrench.nod.requests.Inbox
import rocks.wrench.nod.requests.Responder
import rocks.wrench.nod.store.History
import rocks.wrench.nod.store.LinkStore
import rocks.wrench.nod.store.PhoneKeys
import rocks.wrench.nod.store.Settings
import rocks.wrench.nod.update.Releases
import rocks.wrench.nod.update.Updater

class NodApplication : Application() {
    private companion object {
        const val RENEW_EVERY_MS = 24 * 60 * 60_000L

        // Long enough to reach the relays and sign, with the screen off.
        const val AWAKE_MS = 15_000L
        const val REMEMBERED = 50
    }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    val clock = Clock { System.currentTimeMillis() }
    val settings by lazy { Settings(this) }
    val notifier by lazy { Notifier(this) }
    val links by lazy { LinkStore(File(filesDir, "links.json")) }
    val inbox by lazy { Inbox(clock, File(filesDir, "inbox.json")) }
    val history by lazy { History(File(filesDir, "history.json")) }
    val addresses by lazy { PushAddressBook(this) }

    private val http by lazy { OkHttpClient.Builder().pingInterval(10, TimeUnit.SECONDS).build() }
    private val lines by lazy { Lines(http, clock, scope, ::heard) }
    val keeper by lazy { Keeper(clock, scope, links, inbox, PhoneKeys, addresses, lines, notifier::cancel) }
    val responder by lazy {
        Responder(clock, scope, links, inbox, PhoneKeys, lines, PushSender(http, clock), notifier, history, keeper::drop)
    }

    // A debug build is not the app on GitHub, so it asks a stand-in: adb reverse tcp:8765 tcp:8765
    private val releases by lazy {
        if (BuildConfig.DEBUG) Releases(http, "http://127.0.0.1:8765", "http://127.0.0.1:8765") else Releases.of(http, BuildConfig.REPOSITORY)
    }
    val updater by lazy { Updater(this, releases, scope, clock, notifier::updated) }

    fun linking(phoneName: String) = Linking(clock, links, PhoneKeys, addresses, lines, keeper, phoneName)

    @Volatile
    var mainScreenShowing = false

    val signingKeyLost = MutableStateFlow(false)

    val unlinkedBy = MutableStateFlow<String?>(null)

    val approvedAll: MutableSet<String> = Collections.synchronizedSet(mutableSetOf<String>())
    private val askedAtOnce = Collections.synchronizedSet(mutableSetOf<String>())

    fun approvingAll(id: String) {
        if (approvedAll.size > REMEMBERED) approvedAll.clear()
        approvedAll.add(id)
    }

    // True once per request, so only the surface that shows it first opens the fingerprint check.
    suspend fun askAtOnce(id: String): Boolean {
        val pending = inbox.pending(id) ?: return false
        if (pending.late(clock.now()) || pending.request.secret != null || !settings.askAtOnce.first()) return false
        if (askedAtOnce.size > REMEMBERED) askedAtOnce.clear()
        return askedAtOnce.add(id)
    }

    fun heard(id: String, sealed: ByteArray) {
        if (links.get(id) == null) return
        getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nod:request")
            .acquire(AWAKE_MS)
        scope.launch { responder.receive(id, sealed) }
    }

    suspend fun keepUp() {
        keeper.dropUnfinished()
        val linked = links.links.value.filter { it.confirmed }
        if (linked.isEmpty()) return
        if (PhoneKeys.begin() == PhoneKeys.Begun.Lost) signingKeyLost.value = true
        if (clock.now() - settings.renewedAt() !in 0 until RENEW_EVERY_MS) {
            settings.setRenewedAt(clock.now())
            linked.forEach(addresses::renew)
        }
        keeper.sendCards()
    }

    override fun onCreate() {
        super.onCreate()
        notifier.createChannels()
        inbox.restore { id, sealed ->
            val link = links.get(id)
            val key = PhoneKeys.link(id)
            try {
                if (link == null || key == null) null else Messages.openFromPc(key, link.key.raw, sealed)
            } catch (_: Malformed) {
                null
            }
        }
        scope.launch { keepUp() }
    }
}
