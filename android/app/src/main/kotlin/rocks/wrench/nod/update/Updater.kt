package rocks.wrench.nod.update

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import androidx.core.content.IntentCompat
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import rocks.wrench.nod.BuildConfig
import rocks.wrench.nod.Clock
import rocks.wrench.nod.NodApplication

sealed interface Update {
    data object Unknown : Update
    data object Looking : Update
    data object Newest : Update
    data class Found(val release: Release) : Update
    data class Fetching(val release: Release, val percent: Int) : Update
    data class Installing(val release: Release) : Update
}

data class Trouble(val title: String, val body: String)

class Updater(
    private val context: Context,
    private val releases: Releases,
    private val scope: CoroutineScope,
    private val clock: Clock,
    private val updated: () -> Unit,
) {
    private companion object {
        const val AGAIN_MS = 60 * 60_000L
    }

    private val installer = context.packageManager.packageInstaller
    private var lookedAt = 0L

    val state = MutableStateFlow<Update>(Update.Unknown)
    val trouble = MutableStateFlow<Trouble?>(null)

    // Android's own question, for the screen in front to open.
    val question = MutableStateFlow<Intent?>(null)

    fun look(asked: Boolean) {
        val before = state.value
        if (before != Update.Unknown && before != Update.Newest) return
        if (!asked && clock.now() - lookedAt in 0 until AGAIN_MS) return
        if (!state.compareAndSet(before, Update.Looking)) return
        lookedAt = clock.now()
        scope.launch {
            state.value = try {
                releases.newer(BuildConfig.VERSION_NAME, Build.SUPPORTED_ABIS.toList())?.let(Update::Found) ?: Update.Newest
            } catch (e: Exception) {
                if (asked) trouble.value = Trouble("No answer from GitHub", (e as? Refused)?.message ?: "Try again when you are online.")
                Update.Unknown
            }
        }
    }

    fun get() {
        val found = state.value as? Update.Found ?: return
        val release = found.release
        if (!state.compareAndSet(found, Update.Fetching(release, 0))) return
        scope.launch {
            try {
                install(release)
            } catch (e: IOException) {
                state.value = found
                trouble.value = Trouble("Nod was not updated", (e as? Refused)?.message ?: "The download broke off.")
            }
        }
    }

    private fun install(release: Release) {
        installer.mySessions.forEach { installer.abandonSession(it.sessionId) }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(release.size)
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            try {
                session.openWrite(release.file, 0, release.size).use { file ->
                    releases.fetch(release, file) { state.value = Update.Fetching(release, it) }
                    session.fsync(file)
                }
            } catch (e: IOException) {
                session.abandon()
                throw e
            }
            state.value = Update.Installing(release)
            val answer = Intent(context, InstallReceiver::class.java)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
            session.commit(PendingIntent.getBroadcast(context, id, answer, flags).intentSender)
        }
    }

    fun heard(answer: Intent) {
        val status = answer.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            question.value = IntentCompat.getParcelableExtra(answer, Intent.EXTRA_INTENT, Intent::class.java)
            return
        }
        // Android closed the old version, so it is the new one that hears this.
        if (status == PackageInstaller.STATUS_SUCCESS) return updated()
        val release = (state.value as? Update.Installing)?.release ?: return
        state.value = Update.Found(release)
        when (status) {
            PackageInstaller.STATUS_FAILURE_ABORTED -> Unit
            PackageInstaller.STATUS_FAILURE_STORAGE -> trouble.value = Trouble("Nod was not updated", "This phone has too little space left.")
            else -> trouble.value = Trouble("Nod was not updated", "Android did not accept the file.")
        }
    }
}

class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = (context.applicationContext as NodApplication).updater.heard(intent)
}
