package rocks.wrench.nod.overlay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FaceTest {
    @Test
    fun a_request_is_asked_until_it_is_answered() {
        assertEquals(Face.ASK, Faces.of(answered = false, moreExpected = false, waitedForNext = false))
        assertEquals(Face.ASK, Faces.of(answered = false, moreExpected = true, waitedForNext = true))
    }

    @Test
    fun one_commit_of_several_keeps_its_card_while_the_next_is_awaited() {
        assertEquals(Face.HELD, Faces.of(answered = true, moreExpected = true, waitedForNext = false))
        assertEquals(Face.DONE, Faces.of(answered = true, moreExpected = true, waitedForNext = true))
        assertEquals(Face.DONE, Faces.of(answered = true, moreExpected = false, waitedForNext = false))
    }

    @Test
    fun more_is_expected_only_after_approving_one_of_several() {
        assertTrue(Faces.moreExpected(offered = true, approved = true, approvedAll = false))
        assertFalse(Faces.moreExpected(offered = true, approved = true, approvedAll = true))
        assertFalse(Faces.moreExpected(offered = true, approved = false, approvedAll = false))
        assertFalse(Faces.moreExpected(offered = false, approved = true, approvedAll = false))
    }

    @Test
    fun a_held_card_stays_longer_than_a_plain_answer() {
        assertEquals(1_000L, Faces.staysFor(moreExpected = false))
        assertEquals(5_000L, Faces.staysFor(moreExpected = true))
    }
}
