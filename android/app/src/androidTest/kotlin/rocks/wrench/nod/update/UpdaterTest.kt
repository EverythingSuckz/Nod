package rocks.wrench.nod.update

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.MessageDigest
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.BuildConfig
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.protocol.hex

@RunWith(AndroidJUnit4::class)
class UpdaterTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext.applicationContext as NodApplication
    private val updater = app.updater
    private val installer = app.packageManager.packageInstaller
    private val server = MockWebServer()

    @After
    fun stop() {
        installer.mySessions.forEach { installer.abandonSession(it.sessionId) }
        updater.state.value = Update.Unknown
        updater.trouble.value = null
        updater.question.value = null
        server.close()
    }

    private fun apk(context: Context) = File(context.applicationInfo.sourceDir).readBytes()

    private fun publish(file: ByteArray) {
        val digest = hex(MessageDigest.getInstance("SHA-256").digest(file))
        val assets = listOf("Nod-android-arm64.apk", "Nod-android-armv7.apk").joinToString(",") {
            """{"name":"$it","size":${file.size},"digest":"sha256:$digest"}"""
        }
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) =
                if (request.path == "/releases/latest") {
                    MockResponse().setBody("""{"tag_name":"v99.0.0","assets":[$assets]}""")
                } else {
                    MockResponse().setBody(Buffer().write(file))
                }
        }
        server.start(8765)
    }

    private fun until(what: String, check: () -> Boolean) {
        val end = System.currentTimeMillis() + 30_000
        while (!check()) {
            check(System.currentTimeMillis() < end) { "$what never happened, but ${updater.state.value}, ${updater.trouble.value}" }
            Thread.sleep(20)
        }
    }

    private fun update(file: ByteArray) {
        publish(file)
        updater.look(asked = true)
        until("finding it") { updater.state.value is Update.Found }
        updater.get()
    }

    @Test
    fun a_new_version_comes_as_far_as_androids_own_question() {
        update(apk(app))
        until("the question") { updater.question.value != null }
        assertTrue(updater.state.value is Update.Installing)
        assertEquals(app.packageName, installer.mySessions.single().appPackageName)
        assertNull(updater.trouble.value)
    }

    @Test
    fun the_new_version_says_that_it_is_there() {
        instrumentation.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.POST_NOTIFICATIONS)
        val manager = app.getSystemService(NotificationManager::class.java)
        manager.cancelAll()
        updater.heard(Intent().putExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_SUCCESS))
        until("the note") { manager.activeNotifications.isNotEmpty() }
        val note = manager.activeNotifications.single().notification
        assertEquals("Nod is now ${BuildConfig.VERSION_NAME}", note.extras.getString(Notification.EXTRA_TITLE))
        manager.cancelAll()
    }

    @Test
    fun another_app_is_never_put_forward() {
        update(apk(instrumentation.context))
        until("the refusal") { updater.trouble.value != null }
        assertEquals("Android did not accept the file.", updater.trouble.value?.body)
        assertTrue(updater.state.value is Update.Found)
        assertNull(updater.question.value)
    }
}
