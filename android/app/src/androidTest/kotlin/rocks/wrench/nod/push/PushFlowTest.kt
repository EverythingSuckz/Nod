package rocks.wrench.nod.push

import android.Manifest
import android.app.NotificationManager
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.BatchKind
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.How
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.protocol.Offer
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.store.PhoneKeys

private const val PARENT = "3f9c21e0000000000000000000000000000000aa"

@RunWith(AndroidJUnit4::class)
class PushFlowTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext.applicationContext as NodApplication
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val pc = SoftKey.generate()
    private lateinit var phone: ByteArray

    @Before
    fun link() {
        instrumentation.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.POST_NOTIFICATIONS)
        manager.cancelAll()
        silence()
        phone = PhoneKeys.newLink("test").public
        val push = Push("https://push.example/x", Bytes(SoftKey.generate().public), Bytes(randomBytes(16)))
        app.links.put(
            Link("test", "DESKTOP", Bytes(pc.public), Bytes(pc.public), listOf("wss://relay.example"), app.clock.now(), PhoneKeys.wrap(randomBytes(32)), push, true),
        )
    }

    @After
    fun unlink() {
        app.links.links.value.filter { it.id == "test" }.forEach(app.keeper::drop)
        manager.cancelAll()
        runBlocking { app.settings.reset() }
    }

    private fun silence() = runBlocking {
        app.settings.setBuzz(Buzz.OFF)
        app.settings.setTone(Tone(null))
    }

    private fun commit(subject: String) =
        "tree $PARENT\nparent $PARENT\nauthor A <a@example.com> 1 +0000\ncommitter A <a@example.com> 1 +0000\n\n$subject\n".toByteArray()

    private fun request(ttl: Long = 110) = ToPhone.Request(
        id = Bytes(randomBytes(16)), at = app.clock.now() / 1000, ttl = ttl, pc = "DESKTOP", by = "Claude Code", repo = "Nod", branch = "main",
        reply = Bytes(randomBytes(32)), relays = emptyList(),
    )

    private fun arrives(message: ToPhone, raw: ByteArray = ByteArray(0)) = runBlocking {
        app.responder.receive("test", Messages.sealToPhone(pc, phone, message, raw))
    }

    private fun titled(title: String) =
        manager.activeNotifications.map { it.notification }.filter { it.extras.getString("android.title") == title }

    private fun <T : Any> soon(what: String, look: () -> T?): T {
        val until = SystemClock.uptimeMillis() + 3_000
        while (true) {
            look()?.let { return it }
            if (SystemClock.uptimeMillis() > until) throw AssertionError("$what did not happen in time")
            SystemClock.sleep(20)
        }
    }

    private fun shown(id: Int, channel: String) = soon("notification on $channel") {
        manager.activeNotifications.firstOrNull { it.id == id && it.notification.channelId == channel }?.notification
    }

    private fun gone(title: String) = soon("removing \"$title\"") { Unit.takeIf { titled(title).isEmpty() } }

    @Test
    fun a_request_becomes_a_notification_with_approve_and_deny() {
        val request = request()
        arrives(request, commit("Add flow"))
        val id = app.inbox.waiting.value.single { it.link == "test" }.id
        val notification = shown(Notifier.id(id), Notifier.REQUESTS)
        assertEquals(listOf("Deny", "Approve"), notification.actions.map { it.title.toString() })
        assertEquals("Claude Code wants to sign", notification.extras.getString("android.title"))
        assertEquals("Signing request", notification.publicVersion.extras.getString("android.title"))
        assertTrue("a locked screen does not show the commit", "Add flow" !in notification.publicVersion.extras.toString())

        arrives(ToPhone.Done(request.id, How.ELSEWHERE))
        assertTrue(app.inbox.waiting.value.none { it.link == "test" })
        shown(Notifier.id(id), Notifier.QUIET)
        assertEquals(Outcome.ELSEWHERE, app.history.all().first().outcome)
    }

    @Test
    fun a_request_the_pc_gave_up_on_moves_to_the_quiet_channel() {
        arrives(request(), commit("Add flow"))
        val pending = app.inbox.waiting.value.single { it.link == "test" }
        app.notifier.late(pending)
        val late = soon("the late notification") { titled("Add flow").singleOrNull() }
        assertEquals(Notifier.QUIET, late.channelId)
        assertTrue(manager.activeNotifications.none { it.id == Notifier.id(pending.id) })
        app.notifier.cancel(pending.id)
        gone("Add flow")
    }

    @Test
    fun a_batch_shows_that_it_is_open_and_can_be_stopped() {
        val first = GitObject.parse(commit("one"))
        val batch = Batch.open(Offer(BatchKind.REBASE, 1, 3), first, PARENT, app.clock.now() / 1000)
        app.notifier.batch(app.links.get("test")!!, batch)
        val open = soon("the batch notification") { titled("Signing without asking").singleOrNull() }
        assertEquals(listOf("Stop"), open.actions.map { it.title.toString() })
        app.notifier.batch(app.links.get("test")!!, null)
        gone("Signing without asking")
    }

    @Test
    fun a_pc_that_unlinks_leaves_no_key_behind() {
        arrives(ToPhone.Unlinked)
        assertNull(app.links.get("test"))
        assertEquals("DESKTOP", app.unlinkedBy.value)
        app.unlinkedBy.value = null
    }
}
