package rocks.wrench.nod.overlay

import android.Manifest
import android.app.Notification
import android.app.ActivityManager
import android.app.NotificationManager
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.ViewConfiguration
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.core.app.NotificationCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.push.Notifier
import rocks.wrench.nod.requests.Pending

private const val PARENT = "3f9c21e0000000000000000000000000000000aa"

@RunWith(AndroidJUnit4::class)
class OverlayTest {
    @get:Rule
    val compose = createComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext.applicationContext as NodApplication
    private val manager = app.getSystemService(NotificationManager::class.java)

    @Before
    fun allow() {
        instrumentation.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.POST_NOTIFICATIONS)
        val answer = instrumentation.uiAutomation.executeShellCommand("appops set ${app.packageName} SYSTEM_ALERT_WINDOW allow")
        ParcelFileDescriptor.AutoCloseInputStream(answer).use { it.readBytes() }
        manager.cancelAll()
        // The countdown on the card never rests, and the test would wait for that.
        compose.mainClock.autoAdvance = false
        compose.setContent {}
    }

    @After
    fun clear() {
        app.inbox.forget("test").forEach { app.notifier.cancel(it.id) }
        // A card left over would belong to a test that is over, and never draw again.
        soon("the service stopping") { !running() }
        manager.cancelAll()
    }

    @Suppress("DEPRECATION")
    private fun running() = app.getSystemService(ActivityManager::class.java).getRunningServices(20)
        .any { it.service.className == OverlayService::class.java.name }

    private fun arrives(subject: String, files: List<String> = emptyList()): Pending {
        val commit = GitObject.parse(
            "tree $PARENT\nparent $PARENT\nauthor A <a@example.com> 1 +0000\ncommitter A <a@example.com> 1 +0000\n\n$subject\n".toByteArray(),
        )
        val request = ToPhone.Request(
            id = Bytes(randomBytes(16)), at = app.clock.now() / 1000, ttl = 110, pc = "DESKTOP", by = "Claude Code", repo = "Nod",
            branch = "main", files = files, changed = listOf(files.size.toLong(), 1, 1).takeIf { files.isNotEmpty() }, reply = Bytes(randomBytes(32)), relays = emptyList(),
        )
        return Pending("test", request, commit, app.clock.now()).also { app.inbox.hold(it, ByteArray(0)) }
    }

    private fun soon(what: String, seen: () -> Boolean) {
        val until = SystemClock.uptimeMillis() + 5_000
        while (!seen()) {
            if (SystemClock.uptimeMillis() > until) throw AssertionError("$what did not happen in time")
            compose.mainClock.advanceTimeBy(50)
            SystemClock.sleep(20)
        }
    }

    private fun cards() = compose.onAllNodesWithTag("prompt").fetchSemanticsNodes().size

    private fun show(pending: Pending) {
        assertTrue(OverlayService.show(app, pending.id))
        soon("the card") { cards() == 1 }
    }

    private fun notification(pending: Pending) = manager.activeNotifications.firstOrNull { it.id == Notifier.id(pending.id) }?.notification

    private fun hide() = compose.onNodeWithTag("hide").performSemanticsAction(SemanticsActions.OnClick)

    private fun push(from: Float, by: Float, stepMs: Long, rest: Long = 0) {
        val steps = 10
        compose.onNodeWithTag("prompt").performTouchInput {
            down(percentOffset(0.3f, from))
            repeat(steps) { moveBy(Offset(0f, -by / steps), stepMs) }
            if (rest > 0) move(rest)
            up()
        }
    }

    private fun noted() = compose.onAllNodesWithTag("hidden-note").fetchSemanticsNodes().isNotEmpty()

    private fun assertLeftBehind(pending: Pending) {
        soon("the card going away") { cards() == 0 }
        soon("the note") { noted() }
        soon("the service stopping") { !running() }
        val left = notification(pending)!!
        assertEquals(Notifier.REQUESTS, left.channelId)
        assertEquals(listOf("Deny", "Approve"), left.actions.map { it.title.toString() })
        assertEquals("it does not ring or pop up again", Notification.GROUP_ALERT_SUMMARY, left.groupAlertBehavior)
        assertTrue("Android 16 may keep it in sight", NotificationCompat.isRequestPromotedOngoing(left))
        assertEquals(listOf(pending), app.inbox.waiting.value.filter { it.link == "test" })
    }

    @Test
    fun the_cross_puts_the_card_away_and_leaves_the_request_in_its_notification() {
        val pending = arrives("Add flow")
        show(pending)
        hide()
        assertLeftBehind(pending)

        show(pending)
    }

    @Test
    fun pushing_the_card_up_puts_it_away() {
        val pending = arrives("Add flow")
        show(pending)
        push(from = 0.1f, by = 500f, stepMs = 16)
        assertLeftBehind(pending)
    }

    @Test
    fun the_commit_and_the_buttons_can_be_pushed_as_well() {
        for (from in listOf(0.45f, 0.9f)) {
            val pending = arrives("Pushed at $from")
            show(pending)
            push(from, by = 500f, stepMs = 16)
            assertLeftBehind(pending)
            assertNotNull("nothing was answered", app.inbox.pending(pending.id))
            app.inbox.forget("test").forEach { app.notifier.cancel(it.id) }
        }
    }

    @Test
    fun a_small_push_lets_the_card_come_back() {
        show(arrives("Add flow"))
        for (from in listOf(0.1f, 0.45f)) push(from, by = 100f, stepMs = 40, rest = 300)
        repeat(40) { compose.mainClock.advanceTimeBy(50); SystemClock.sleep(10) }
        assertEquals(1, cards())
        assertEquals(false, noted())
        val top = compose.onNodeWithTag("prompt").fetchSemanticsNode().positionInWindow.y
        push(from = 0.1f, by = 60f, stepMs = 40, rest = 300)
        soon("the card resting where it was") { compose.onNodeWithTag("prompt").fetchSemanticsNode().positionInWindow.y == top }
    }

    @Test
    fun the_card_stays_under_the_finger() {
        show(arrives("Add flow"))
        repeat(20) { compose.mainClock.advanceTimeBy(50); SystemClock.sleep(10) }
        fun top() = compose.onNodeWithTag("prompt").fetchSemanticsNode().positionInWindow.y
        for (from in listOf(0.1f, 0.45f)) {
            val rest = top()
            compose.onNodeWithTag("prompt").performTouchInput { down(percentOffset(0.3f, from)) }
            repeat(10) {
                compose.onNodeWithTag("prompt").performTouchInput { moveBy(Offset(0f, -20f)) }
                compose.mainClock.advanceTimeByFrame()
                SystemClock.sleep(16)
            }
            val slop = ViewConfiguration.get(app).scaledTouchSlop
            assertEquals(200f - slop, rest - top(), 4f)
            compose.onNodeWithTag("prompt").performTouchInput { cancel() }
            soon("the card coming back") { top() == rest }
        }
    }

    @Test
    fun flicking_to_the_end_of_a_long_list_keeps_the_card() {
        show(arrives("Many files", (1..60).map { "src/part/file$it.kt" }))
        compose.onNodeWithTag("prompt-all-files").performSemanticsAction(SemanticsActions.OnClick)
        repeat(20) { compose.mainClock.advanceTimeBy(50); SystemClock.sleep(10) }
        repeat(12) {
            push(from = 0.6f, by = 600f, stepMs = 8)
            repeat(6) { compose.mainClock.advanceTimeBy(50); SystemClock.sleep(5) }
        }
        soon("the end of the list") { compose.onAllNodesWithText("file60.kt", substring = true).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(1, cards())
        assertEquals(false, noted())
        push(from = 0.05f, by = 500f, stepMs = 16)
        soon("the card going away") { cards() == 0 }
    }

    @Test
    fun the_next_request_shows_although_the_last_card_was_just_put_away() {
        val first = arrives("One")
        show(first)
        hide()
        val second = arrives("Two")
        assertTrue(OverlayService.show(app, second.id))
        SystemClock.sleep(3_000)
        soon("the next card") { cards() == 1 && compose.onAllNodesWithText("Two").fetchSemanticsNodes().isNotEmpty() }
        soon("both notifications") { notification(first) != null && notification(second) != null }
        assertEquals(false, noted())
    }
}
