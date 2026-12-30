package rocks.wrench.nod.push

import android.Manifest
import android.app.AlarmManager
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import android.provider.Settings as SystemSettings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import rocks.wrench.nod.BuildConfig
import rocks.wrench.nod.MainActivity
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.R
import rocks.wrench.nod.overlay.OverlayService
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.requests.Shows
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.ui.ConfirmActivity
import rocks.wrench.nod.ui.Format
import rocks.wrench.nod.ui.PromptActivity

class Notifier(private val app: NodApplication) : Shows {
    companion object {
        const val REQUESTS = "asking"
        private const val REQUESTS_WITH_SOUND = "requests"
        const val QUIET = "quiet"
        const val EXTRA_REQUEST_ID = "request_id"
        const val EXTRA_BATCH = "batch"
        const val ACTION_DENY = "rocks.wrench.nod.DENY"
        const val ACTION_LAPSE = "rocks.wrench.nod.LAPSE"
        const val ACTION_STOP_BATCH = "rocks.wrench.nod.STOP_BATCH"
        private const val OUTCOME_SHOWN_MS = 6_000L
        private const val UNLINKED_ID = 1
        private const val UPDATED_ID = 2
        private const val IMMUTABLE = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT

        fun id(name: String): Int = name.hashCode()
        private fun batchId(link: Link) = id("batch ${link.id}")

        private fun lateId(requestId: String) = id("late $requestId")
    }

    private val alert = Alert(app, app.settings)
    private val manager get() = NotificationManagerCompat.from(app)

    fun createChannels() {
        val system = app.getSystemService(NotificationManager::class.java)
        system.deleteNotificationChannel(REQUESTS_WITH_SOUND)
        system.createNotificationChannel(
            NotificationChannel(REQUESTS, "Signing requests", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Asks you to approve or deny a commit"
                lockscreenVisibility = Notification.VISIBILITY_PRIVATE
                setSound(null, null)
                enableVibration(false)
            },
        )
        system.createNotificationChannel(
            NotificationChannel(QUIET, "Results and notes", NotificationManager.IMPORTANCE_LOW).apply {
                description = "What happened to a request, and batches being signed"
            },
        )
    }

    fun enabled(): Boolean = manager.areNotificationsEnabled()

    private fun post(id: Int, notification: Notification) {
        if (!enabled()) return
        try {
            manager.notify(id, notification)
        } catch (_: SecurityException) {
        }
    }

    // What the owner turned down in Android's own settings stays quiet.
    private suspend fun alert() {
        val channel = app.getSystemService(NotificationManager::class.java).getNotificationChannel(REQUESTS)
        if (enabled() && !hiddenNow() && (channel?.importance ?: 0) >= NotificationManager.IMPORTANCE_DEFAULT) alert.play()
    }

    fun tryOut(buzz: Buzz) = alert.buzz(buzz)

    fun hush() = alert.stop()

    private fun builder(channel: String, title: String, text: String?) =
        NotificationCompat.Builder(app, channel).setSmallIcon(R.drawable.ic_nod).setContentTitle(title).setContentText(text)

    private fun activity(target: Class<*>, requestId: String, code: Int): PendingIntent {
        val intent = Intent(app, target)
            .putExtra(EXTRA_REQUEST_ID, requestId)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        return PendingIntent.getActivity(app, id(requestId) + code, intent, IMMUTABLE)
    }

    private fun home(): PendingIntent = PendingIntent.getActivity(app, 0, Intent(app, MainActivity::class.java), IMMUTABLE)

    private fun broadcast(action: String, id: String): PendingIntent {
        val intent = Intent(app, ActionReceiver::class.java).setAction(action).putExtra(EXTRA_REQUEST_ID, id)
        return PendingIntent.getBroadcast(app, id(id), intent, IMMUTABLE)
    }

    private fun NotificationCompat.Builder.asking(pending: Pending): NotificationCompat.Builder {
        val open = activity(PromptActivity::class.java, pending.id, 2)
        // A possible secret is not something to approve without having seen it.
        val approve = if (pending.request.secret != null) {
            NotificationCompat.Action.Builder(0, "Review", open).build()
        } else {
            NotificationCompat.Action.Builder(0, "Approve", activity(ConfirmActivity::class.java, pending.id, 1))
                // From a lock screen the system asks for the unlock before it runs Approve.
                .setAuthenticationRequired(true)
                .build()
        }
        val details = listOfNotNull(Format.title(pending), Format.where(pending.request), "From ${Format.pc(pending)}") +
            Format.warnings(pending.request).values
        return setStyle(NotificationCompat.BigTextStyle().bigText(details.joinToString("\n")))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(builder(REQUESTS, "Signing request", "From ${Format.pc(pending)}").build())
            .setAutoCancel(false)
            .setTimeoutAfter((pending.keptUntil - app.clock.now()).coerceAtLeast(1_000))
            .setContentIntent(open)
            .addAction(0, "Deny", broadcast(ACTION_DENY, pending.id))
            .addAction(approve)
    }

    // Quiet while a card shows the same request. Left behind, it stays in sight like a call.
    fun request(pending: Pending, fullScreen: Boolean, quiet: Boolean, note: String? = null, leftBehind: Boolean = false): Notification =
        builder(REQUESTS, note ?: Format.heading(pending), Format.title(pending))
            .asking(pending)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setSilent(quiet)
            .setRequestPromotedOngoing(leftBehind)
            .setOnlyAlertOnce(note == null)
            .setOngoing(true)
            .setWhen(pending.expiresAt)
            .setUsesChronometer(true)
            .setChronometerCountDown(true)
            .apply { if (fullScreen) setFullScreenIntent(activity(PromptActivity::class.java, pending.id, 2), true) }
            .build()

    // Set as an alarm as well, because the system may put the app to sleep before the time is up.
    private fun lapseAlarm(pending: Pending) {
        val alarms = app.getSystemService(AlarmManager::class.java)
        alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, pending.expiresAt, broadcast(ACTION_LAPSE, pending.id))
    }

    override suspend fun ask(pending: Pending, note: String?) {
        if (note == null) lapseAlarm(pending)
        app.scope.launch { alert() }
        val surface = chooseSurface(
            locked = app.getSystemService(KeyguardManager::class.java).isKeyguardLocked,
            screenOn = app.getSystemService(PowerManager::class.java).isInteractive,
            overlaySetting = app.settings.overlay.first(),
            overlayAllowed = SystemSettings.canDrawOverlays(app),
            appInFront = app.mainScreenShowing,
        )
        if (surface == Surface.OVERLAY && OverlayService.show(app, pending.id)) return
        val quiet = surface == Surface.HEADS_UP && app.mainScreenShowing
        post(id(pending.id), request(pending, surface == Surface.FULL_SCREEN, quiet, note))
    }

    fun show(pending: Pending) = post(id(pending.id), request(pending, fullScreen = false, quiet = false))

    // The full-screen card went away without an answer: the notification stays to answer from.
    fun leave(pending: Pending) {
        hush()
        post(id(pending.id), request(pending, fullScreen = false, quiet = true, leftBehind = true))
    }

    override fun late(pending: Pending) {
        cancel(pending.id)
        if (pending.request.test) return
        post(lateId(pending.id), builder(QUIET, Format.title(pending), Format.late(pending)).asking(pending).build())
    }

    private fun quiet(id: Int, title: String, text: String, timeout: Long? = null) {
        val notification = builder(QUIET, title, text)
            .setAutoCancel(true)
            .apply { if (timeout != null) setTimeoutAfter(timeout) }
            .build()
        post(id, notification)
    }

    override fun outcome(pending: Pending, outcome: String) {
        cancel(pending.id)
        if (outcome == Outcome.BATCH) return
        val text = "${Format.title(pending)}, from ${Format.pc(pending)}"
        quiet(id(pending.id), Format.outcome(outcome), text, OUTCOME_SHOWN_MS)
    }

    override fun batch(link: Link, batch: Batch?) {
        val now = app.clock.now()
        if (batch == null || !batch.alive(now / 1000)) return manager.cancel(batchId(link))
        val notification = builder(QUIET, "Signing without asking", Format.batchLeft(batch, link.pc))
            .setOngoing(true)
            .setWhen(batch.expiresAt * 1000)
            .setUsesChronometer(true)
            .setChronometerCountDown(true)
            .setTimeoutAfter((batch.expiresAt * 1000 - now).coerceAtLeast(1_000))
            .setContentIntent(home())
            .addAction(0, "Stop", broadcast(ACTION_STOP_BATCH, link.id))
            .build()
        post(batchId(link), notification)
    }

    override fun unlinked(pc: String) {
        app.unlinkedBy.value = pc
        if (app.mainScreenShowing) return
        val notification = builder(REQUESTS, "$pc unlinked this phone", "It can no longer ask you to sign.")
            .setContentIntent(home())
            .setAutoCancel(true)
            .build()
        post(UNLINKED_ID, notification)
        app.scope.launch { alert() }
    }

    fun updated() =
        post(UPDATED_ID, builder(QUIET, "Nod is now ${BuildConfig.VERSION_NAME}", null).setContentIntent(home()).setAutoCancel(true).build())

    override fun unreadable(link: Link, why: String) {
        post(id(link.id), builder(REQUESTS, "A request from ${link.pc} could not be shown", "$why Answer it on the PC.").setAutoCancel(true).build())
        app.scope.launch { alert() }
    }

    override fun cancel(id: String) {
        alert.stop()
        manager.cancel(id(id))
        manager.cancel(lateId(id))
        app.getSystemService(AlarmManager::class.java).cancel(broadcast(ACTION_LAPSE, id))
        OverlayService.hide(app, id)
    }

    fun letThroughQuiet(): Boolean =
        app.getSystemService(NotificationManager::class.java).getNotificationChannel(REQUESTS)?.canBypassDnd() == true

    fun hiddenNow(): Boolean =
        hiddenByQuiet(app.getSystemService(NotificationManager::class.java).currentInterruptionFilter, letThroughQuiet())

    fun canUseFullScreen(): Boolean =
        Build.VERSION.SDK_INT < 34 || app.getSystemService(NotificationManager::class.java).canUseFullScreenIntent()

    fun hasNotificationPermission(): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            ContextCompat.checkSelfPermission(app, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
}
