package rocks.wrench.nod.protocol

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class BatchKind {
    @SerialName("rebase")
    REBASE,

    @SerialName("run")
    RUN,
}

@Serializable
data class Offer(val kind: BatchKind, val step: Int, val total: Int) {
    val remaining: Int get() = (total.toLong() + 1 - step.coerceAtLeast(1)).coerceIn(0, Batch.MOST.toLong()).toInt()

    val isLast: Boolean get() = kind == BatchKind.REBASE && step >= total

    val makesSense: Boolean
        get() {
            val stepsFit = if (kind == BatchKind.RUN) step == 0 else step in 1..total
            return stepsFit && remaining >= 2
        }
}

// Keeps a batch to the work it was approved for, going only by the commits themselves.
@Serializable
data class Batch(
    val kind: BatchKind,
    val left: Int,
    val openedAt: Long,
    val lastAt: Long,
    val made: List<Made>,
) {
    @Serializable
    data class Made(val id: String, val parent: String?)

    val expiresAt: Long
        get() = if (kind == BatchKind.RUN) minOf(openedAt + CAP_SECS, lastAt + QUIET_SECS) else openedAt + CAP_SECS

    fun alive(now: Long) = left > 0 && now >= openedAt && now < expiresAt

    // A commit belongs when it sits on one already signed here, or redoes one of them.
    fun allows(commit: GitObject, now: Long): Boolean {
        val parent = commit.firstParent ?: return false
        return alive(now) && commit.kind == Kind.COMMIT && made.any { it.id == parent || it.parent == parent }
    }

    // The PC says which commits are part of a rebase. That can end a batch early and never stretch it.
    fun goesOnWith(offer: Offer?) = kind == BatchKind.RUN || offer?.kind == BatchKind.REBASE

    fun signed(commit: GitObject, id: String, now: Long) =
        copy(left = (left - 1).coerceAtLeast(0), lastAt = now, made = made + Made(id, commit.firstParent))

    companion object {
        const val CAP_SECS = 900L

        const val QUIET_SECS = 30L

        const val RUN_LIMIT = 25

        // Commits a rebase may sign beyond the number it showed, for ones redone after a conflict.
        const val SPARE = 3

        // The most any batch may sign, whatever the PC says. A longer rebase asks again.
        const val MOST = 50

        fun open(offer: Offer, commit: GitObject, id: String, now: Long): Batch {
            val covered =
                if (offer.kind == BatchKind.RUN) minOf(offer.remaining, RUN_LIMIT) else minOf(offer.remaining + SPARE, MOST)
            return Batch(offer.kind, covered - 1, now, now, listOf(Made(id, commit.firstParent)))
        }
    }
}
