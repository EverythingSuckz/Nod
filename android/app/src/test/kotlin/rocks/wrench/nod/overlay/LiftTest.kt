package rocks.wrench.nod.overlay

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiftTest {
    private fun leaves(y: Float, velocity: Float) = Lift.leaves(y, velocity, far = 100f, fast = 500f)

    @Test
    fun a_card_pushed_far_enough_leaves() {
        assertTrue(leaves(y = -100f, velocity = 0f))
        assertFalse(leaves(y = -99f, velocity = 0f))
    }

    @Test
    fun a_short_flick_up_is_enough() {
        assertTrue(leaves(y = -10f, velocity = -500f))
        assertFalse(leaves(y = -10f, velocity = -499f))
    }

    @Test
    fun a_card_thrown_back_down_stays() {
        assertFalse(leaves(y = -300f, velocity = 500f))
    }

    @Test
    fun a_card_nobody_pushed_stays() {
        assertFalse(leaves(y = 0f, velocity = -5_000f))
    }
}
