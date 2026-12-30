package rocks.wrench.nod.overlay

enum class Face {
    ASK,

    // Approved, with more of the same batch expected: the card keeps its shape for the next one.
    HELD,

    DONE,
}

object Faces {
    const val ANSWER_SHOWN_MS = 1_000L

    const val NEXT_WAIT_MS = 4_000L

    fun moreExpected(offered: Boolean, approved: Boolean, approvedAll: Boolean): Boolean =
        offered && approved && !approvedAll

    fun of(answered: Boolean, moreExpected: Boolean, waitedForNext: Boolean): Face = when {
        !answered -> Face.ASK
        moreExpected && !waitedForNext -> Face.HELD
        else -> Face.DONE
    }

    fun staysFor(moreExpected: Boolean): Long = (if (moreExpected) NEXT_WAIT_MS else 0L) + ANSWER_SHOWN_MS
}
