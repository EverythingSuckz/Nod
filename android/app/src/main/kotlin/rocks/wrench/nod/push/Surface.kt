package rocks.wrench.nod.push

import android.app.NotificationManager

enum class Surface { FULL_SCREEN, OVERLAY, HEADS_UP }

// With Nod's own screen in front the request already shows there, so no card goes on top.
fun chooseSurface(
    locked: Boolean,
    screenOn: Boolean,
    overlaySetting: Boolean,
    overlayAllowed: Boolean,
    appInFront: Boolean = false,
): Surface =
    when {
        locked || !screenOn -> Surface.FULL_SCREEN
        overlaySetting && overlayAllowed && !appInFront -> Surface.OVERLAY
        else -> Surface.HEADS_UP
    }

// Only the priority setting of Do Not Disturb can let the requests through.
fun hiddenByQuiet(filter: Int, letThrough: Boolean): Boolean =
    when (filter) {
        NotificationManager.INTERRUPTION_FILTER_PRIORITY -> !letThrough
        NotificationManager.INTERRUPTION_FILTER_ALARMS, NotificationManager.INTERRUPTION_FILTER_NONE -> true
        else -> false
    }
