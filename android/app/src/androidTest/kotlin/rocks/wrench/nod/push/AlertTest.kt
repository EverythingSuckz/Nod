package rocks.wrench.nod.push

import android.net.Uri
import android.provider.Settings.System.DEFAULT_NOTIFICATION_URI
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.NodApplication

@RunWith(AndroidJUnit4::class)
class AlertTest {
    private val app = ApplicationProvider.getApplicationContext<NodApplication>()

    @After
    fun put_back(): Unit = runBlocking { app.settings.reset() }

    @Test
    fun a_new_phone_vibrates_short_with_its_own_tone(): Unit = runBlocking {
        app.settings.reset()
        assertEquals(Buzz.SHORT, app.settings.buzz.first())
        assertEquals(Tone(DEFAULT_NOTIFICATION_URI), app.settings.tone.first())
        assertEquals("Default", app.settings.tone.first().title(app))
    }

    @Test
    fun what_was_chosen_is_kept(): Unit = runBlocking {
        app.settings.setBuzz(Buzz.DOUBLE)
        assertEquals(Buzz.DOUBLE, app.settings.buzz.first())
        val tone = Tone(Uri.parse("content://media/internal/audio/media/1"))
        app.settings.setTone(tone)
        assertEquals(tone, app.settings.tone.first())
        app.settings.setTone(Tone(null))
        assertEquals(Tone(null), app.settings.tone.first())
        assertEquals("None", Tone(null).title(app))
    }
}
