package rocks.wrench.nod.push

import android.app.NotificationManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SurfaceTest {
    @Test
    fun a_locked_or_dark_phone_gets_the_full_screen_prompt() {
        assertEquals(Surface.FULL_SCREEN, chooseSurface(locked = true, screenOn = true, overlaySetting = true, overlayAllowed = true))
        assertEquals(Surface.FULL_SCREEN, chooseSurface(locked = false, screenOn = false, overlaySetting = false, overlayAllowed = false))
    }

    @Test
    fun the_floating_card_needs_both_the_setting_and_the_permission() {
        assertEquals(Surface.OVERLAY, chooseSurface(locked = false, screenOn = true, overlaySetting = true, overlayAllowed = true))
        assertEquals(Surface.HEADS_UP, chooseSurface(locked = false, screenOn = true, overlaySetting = true, overlayAllowed = false))
        assertEquals(Surface.HEADS_UP, chooseSurface(locked = false, screenOn = true, overlaySetting = false, overlayAllowed = true))
    }

    @Test
    fun no_floating_card_over_nods_own_screen() {
        assertEquals(Surface.HEADS_UP, chooseSurface(locked = false, screenOn = true, overlaySetting = true, overlayAllowed = true, appInFront = true))
        assertEquals(Surface.FULL_SCREEN, chooseSurface(locked = true, screenOn = true, overlaySetting = true, overlayAllowed = true, appInFront = true))
    }

    @Test
    fun do_not_disturb_hides_requests_until_the_owner_lets_them_through() {
        assertFalse(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_ALL, letThrough = false))
        assertFalse(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_UNKNOWN, letThrough = false))
        assertTrue(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_PRIORITY, letThrough = false))
        assertFalse(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_PRIORITY, letThrough = true))
        assertTrue(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_ALARMS, letThrough = true))
        assertTrue(hiddenByQuiet(NotificationManager.INTERRUPTION_FILTER_NONE, letThrough = true))
    }
}
