package rocks.wrench.nod.push

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.net.Uri
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.VibratorManager
import android.provider.Settings.System.DEFAULT_NOTIFICATION_URI
import androidx.core.net.toUri
import kotlinx.coroutines.flow.first
import rocks.wrench.nod.store.Settings

// `beats` are milliseconds of rest and of vibrating, in turns.
enum class Buzz(val title: String, vararg val beats: Long) {
    OFF("Off"),
    SHORT("Short", 0, 250),
    DOUBLE("Double", 0, 180, 140, 180),
    LONG("Long", 0, 900);

    companion object {
        val DEFAULT = SHORT

        fun named(name: String?): Buzz = entries.firstOrNull { it.name == name } ?: DEFAULT
    }
}

// Played by Nod itself: the card has no notification, and a channel cannot be changed later.
class Alert(private val context: Context, private val settings: Settings) {
    private val vibrator = context.getSystemService(VibratorManager::class.java).defaultVibrator
    private val sounds = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_NOTIFICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()
    private var playing: Ringtone? = null

    suspend fun play() {
        val phone = context.getSystemService(AudioManager::class.java)
        if (phone.ringerMode == AudioManager.RINGER_MODE_SILENT) return
        buzz(settings.buzz.first())
        if (phone.ringerMode == AudioManager.RINGER_MODE_NORMAL) sound(settings.tone.first())
    }

    fun buzz(buzz: Buzz) {
        vibrator.cancel()
        if (buzz == Buzz.OFF) return
        val effect = VibrationEffect.createWaveform(buzz.beats, -1)
        if (Build.VERSION.SDK_INT >= 33) {
            vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_NOTIFICATION))
        } else {
            @Suppress("DEPRECATION")
            vibrator.vibrate(effect, sounds)
        }
    }

    @Synchronized
    private fun sound(tone: Tone) {
        playing?.stop()
        val uri = tone.uri ?: return
        // A tone that was deleted since is replaced by the phone's own.
        playing = (RingtoneManager.getRingtone(context, uri) ?: RingtoneManager.getRingtone(context, DEFAULT_NOTIFICATION_URI))
            ?.apply { audioAttributes = sounds }
            ?.also { it.play() }
    }

    @Synchronized
    fun stop() {
        vibrator.cancel()
        playing?.stop()
        playing = null
    }
}

// No address means no tone.
@JvmInline
value class Tone(val uri: Uri?) {
    fun title(context: Context): String = when (uri) {
        null -> "None"
        DEFAULT_NOTIFICATION_URI -> "Default"
        else -> RingtoneManager.getRingtone(context, uri)?.getTitle(context) ?: "Default"
    }

    fun saved(): String = uri?.toString().orEmpty()

    companion object {
        fun of(saved: String?): Tone = when (saved) {
            null -> Tone(DEFAULT_NOTIFICATION_URI)
            "" -> Tone(null)
            else -> Tone(saved.toUri())
        }
    }
}
