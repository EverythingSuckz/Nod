package rocks.wrench.nod.overlay

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.unit.Velocity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

// Pushed up far or fast enough the card leaves, if `onAway` lets it. Otherwise it comes back.
class Lift(
    private val scope: CoroutineScope,
    private val far: Float,
    private val fast: Float,
    private val onAway: () -> Boolean,
) : NestedScrollConnection {
    companion object {
        fun leaves(y: Float, velocity: Float, far: Float, fast: Float): Boolean =
            y < 0f && (velocity <= -fast || (y <= -far && velocity < fast))
    }

    var y by mutableFloatStateOf(0f)
        private set
    private var velocity = 0f
    private var motion: Job? = null

    // Whoever flicks to the end of a long list must not throw the card away.
    private var listScrolls = false

    fun drag(by: Float) {
        motion?.cancel()
        y = (y + by).coerceAtMost(0f)
    }

    fun release(velocity: Float) {
        if (y == 0f) return
        this.velocity = velocity
        if (leaves(y, velocity, far, fast) && onAway()) return
        motion = scope.launch { glide(0f) }
    }

    suspend fun away(distance: Float) {
        motion?.cancel()
        glide(-distance)
    }

    fun reset() {
        motion?.cancel()
        y = 0f
        velocity = 0f
        listScrolls = false
    }

    private suspend fun glide(to: Float) {
        val from = velocity
        velocity = 0f
        animate(y, to, from, spring(Spring.DampingRatioNoBouncy, Spring.StiffnessMedium, visibilityThreshold = 1f)) { at, _ ->
            y = at.coerceAtMost(0f)
        }
    }

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput || y == 0f || available.y <= 0f) return Offset.Zero
        val down = available.y.coerceAtMost(-y)
        drag(down)
        return Offset(0f, down)
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput) return Offset.Zero
        if (consumed.y != 0f) listScrolls = true
        if (listScrolls || available.y >= 0f) return Offset.Zero
        drag(available.y)
        return Offset(0f, available.y)
    }

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (y == 0f) return Velocity.Zero
        release(available.y)
        return available
    }
}
