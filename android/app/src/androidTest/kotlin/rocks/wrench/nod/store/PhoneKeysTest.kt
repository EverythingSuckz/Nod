package rocks.wrench.nod.store

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeNoException
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.protocol.P256
import rocks.wrench.nod.protocol.SoftKey

@RunWith(AndroidJUnit4::class)
class PhoneKeysTest {
    @After
    fun clean() {
        PhoneKeys.forgetSigning()
        PhoneKeys.deleteLink("test")
    }

    @Test
    fun a_link_key_agrees_with_the_other_side() {
        val pc = SoftKey.generate()
        val made = PhoneKeys.newLink("test")
        val kept = PhoneKeys.link("test")!!
        assertArrayEquals(made.public, kept.public)
        assertArrayEquals(pc.agree(made.public), kept.agree(pc.public))
        PhoneKeys.deleteLink("test")
        assertNull(PhoneKeys.link("test"))
    }

    @Test
    fun signing_keys_need_the_owner() {
        PhoneKeys.forgetSigning()
        assertNull(PhoneKeys.points())
        assertEquals(PhoneKeys.Begun.Lost, PhoneKeys.begin())
        val keys = try {
            PhoneKeys.signing()
        } catch (none: NoScreenLock) {
            return assumeNoException("this phone has no screen lock", none)
        }
        assertFalse(keys.sign.contentEquals(keys.batch))
        assertArrayEquals("asked again, they are the same keys", keys.sign, PhoneKeys.signing().sign)
        val begun = PhoneKeys.begin()
        assertTrue(begun is PhoneKeys.Begun.Ready)
        val signature = (begun as PhoneKeys.Begun.Ready).signature
        signature.update(byteArrayOf(1))
        assertTrue("no signature without the check", runCatching { signature.sign() }.isFailure)
        val message = "a commit".toByteArray()
        PhoneKeys.signBatch(message)?.let { assertTrue(P256.verify(keys.batch, message, it)) }
    }

    @Test
    fun a_wrapped_secret_comes_back_and_changes_are_noticed() {
        val secret = ByteArray(32) { it.toByte() }
        val wrapped = SecretBox.wrap(secret)
        assertFalse("each wrap is different", wrapped.contentEquals(SecretBox.wrap(secret)))
        assertArrayEquals(secret, SecretBox.unwrap(wrapped))
        val changed = wrapped.copyOf().also { it[it.size - 1] = (it[it.size - 1].toInt() xor 1).toByte() }
        assertNull(SecretBox.unwrap(changed))
        assertNull(SecretBox.unwrap(ByteArray(5)))
    }

    @Test
    fun settings_start_safe() = runBlocking<Unit> {
        val settings = Settings(InstrumentationRegistry.getInstrumentation().targetContext)
        settings.reset()
        assertFalse(settings.overlay.first())
        assertFalse(settings.allowScreenLock.first())
        assertFalse(settings.askAtOnce.first())
    }
}
