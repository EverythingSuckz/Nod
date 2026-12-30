package rocks.wrench.nod.overlay

import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.PixelFormat
import android.os.Build
import android.os.IBinder
import android.provider.Settings as SystemSettings
import android.view.Gravity
import android.view.WindowInsets
import android.view.WindowManager
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.WindowInsets as ScreenInsets
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.lifecycle.setViewTreeViewModelStoreOwner
import androidx.savedstate.SavedStateRegistry
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.R
import rocks.wrench.nod.push.Notifier
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.ui.ConfirmActivity
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.ui.AnswerDone
import rocks.wrench.nod.ui.HiddenNote
import rocks.wrench.nod.ui.PromptCard
import rocks.wrench.nod.ui.theme.NodTheme

// A foreground service, so the card stays up for the life of the request.
class OverlayService : Service() {
    companion object {
        private const val ACTION_HIDE = "rocks.wrench.nod.overlay.HIDE"
        private const val ACTION_STEP_ASIDE = "rocks.wrench.nod.overlay.STEP_ASIDE"
        private const val PLACEHOLDER_ID = 1
        private const val EXIT_MS = 450L
        private const val SETTLED_MS = 250L
        private const val NOTE_SHOWN_MS = 1_600L
        private const val ASIDE_MS = 2_600L
        private const val BELOW_TOP = 48

        // Compose drops a move that stays on the same spot, as every other one does on a card that follows.
        private const val TRAILING = 0.999f
        private val EDGES = WindowInsets.Type.navigationBars() or WindowInsets.Type.displayCutout()
        private val FAR = 72.dp
        private val FAST = 400.dp
        private const val PASSIVE = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
        private const val TYPING = WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN

        fun show(context: Context, requestId: String): Boolean {
            if (!SystemSettings.canDrawOverlays(context)) return false
            val intent = Intent(context, OverlayService::class.java).putExtra(Notifier.EXTRA_REQUEST_ID, requestId)
            return try {
                ContextCompat.startForegroundService(context, intent)
                true
            } catch (_: RuntimeException) {
                false
            }
        }

        fun stepAside(context: Context) {
            if (current == null) return
            context.startService(Intent(context, OverlayService::class.java).setAction(ACTION_STEP_ASIDE))
        }

        fun hide(context: Context, requestId: String) {
            if (current != requestId) return
            context.startService(Intent(context, OverlayService::class.java).setAction(ACTION_HIDE))
        }

        @Volatile
        private var current: String? = null
    }

    private class Owner : LifecycleOwner, SavedStateRegistryOwner, ViewModelStoreOwner {
        private val registry = LifecycleRegistry(this)
        private val saved = SavedStateRegistryController.create(this)
        override val lifecycle: Lifecycle get() = registry
        override val savedStateRegistry: SavedStateRegistry get() = saved.savedStateRegistry
        override val viewModelStore = ViewModelStore()

        fun start() {
            saved.performAttach()
            saved.performRestore(null)
            registry.currentState = Lifecycle.State.RESUMED
        }

        fun stop() {
            registry.currentState = Lifecycle.State.DESTROYED
            viewModelStore.clear()
        }
    }

    private val main = MainScope()
    private var view: ComposeView? = null
    private var owner: Owner? = null
    private var watcher: Job? = null
    private val shownId = mutableStateOf<String?>(null)
    private val hiddenId = mutableStateOf<String?>(null)
    private val leftBehind = mutableStateOf(false)
    private val offered = mutableSetOf<String>()

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as NodApplication
        val requestId = intent?.getStringExtra(Notifier.EXTRA_REQUEST_ID)
        val pending = requestId?.let(app.inbox::pending)
        if (intent?.action == ACTION_STEP_ASIDE) {
            close()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_HIDE) {
            closeSoon(current, staysFor(app, current))
            return START_NOT_STICKY
        }
        if (pending == null || !SystemSettings.canDrawOverlays(this)) {
            // Started as a foreground service, so it must become one for a moment before stopping.
            val placeholder = NotificationCompat.Builder(this, Notifier.QUIET).setSmallIcon(R.drawable.ic_nod).build()
            runCatching { stayWith(PLACEHOLDER_ID, placeholder) }
            close()
            return START_NOT_STICKY
        }
        stayWith(Notifier.id(requestId), app.notifier.request(pending, fullScreen = false, quiet = true))
        current = requestId
        attach(app, requestId)
        return START_NOT_STICKY
    }

    private fun stayWith(id: Int, notification: Notification) {
        val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        ServiceCompat.startForeground(this, id, notification, type)
    }

    // A card that is still up changes to the new request in place.
    private fun attach(app: NodApplication, requestId: String) {
        shownId.value = requestId
        hiddenId.value = null
        if (view == null && !addCard(app)) {
            main.launch { app.inbox.pending(requestId)?.let { stopAndNotify(app, it.id) } }
            return
        }
        main.launch {
            if (app.askAtOnce(requestId)) {
                startActivity(
                    Intent(this@OverlayService, ConfirmActivity::class.java)
                        .putExtra(Notifier.EXTRA_REQUEST_ID, requestId)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
        }
        if (app.inbox.pending(requestId)?.request?.offer?.makesSense == true) offered += requestId
        watcher?.cancel()
        watcher = main.launch {
            app.inbox.waiting.collect { waiting ->
                if (waiting.none { it.id == requestId }) {
                    closeSoon(requestId, staysFor(app, requestId))
                }
            }
        }
    }

    private fun addCard(app: NodApplication): Boolean {
        val lifecycle = Owner()
        val card = ComposeView(this).apply {
            setViewTreeLifecycleOwner(lifecycle)
            setViewTreeSavedStateRegistryOwner(lifecycle)
            setViewTreeViewModelStoreOwner(lifecycle)
            setContent {
                NodTheme {
                    val requestId = shownId.value ?: return@NodTheme
                    val waiting by app.inbox.waiting.collectAsState()
                    val answering by app.inbox.answering.collectAsState()
                    val undelivered by app.responder.undelivered.collectAsState()
                    val pending = waiting.firstOrNull { it.id == requestId }
                    val cards = remember { mutableStateMapOf<String, Pending>() }
                    if (pending != null) cards[requestId] = pending
                    val outcomes by app.responder.outcomes.collectAsState()
                    val answer = outcomes[requestId].takeIf { pending == null && (it == Outcome.APPROVED || it == Outcome.DENIED) }
                    val more = Faces.moreExpected(
                        offered = cards[requestId]?.request?.offer?.makesSense == true,
                        approved = answer == Outcome.APPROVED,
                        approvedAll = requestId in app.approvedAll,
                    )
                    var waitedForNext by remember(requestId) { mutableStateOf(false) }
                    var answerSeen by remember(requestId) { mutableStateOf(false) }
                    LaunchedEffect(requestId, answer) {
                        if (answer != null) {
                            if (more) delay(Faces.NEXT_WAIT_MS)
                            waitedForNext = true
                            delay(Faces.ANSWER_SHOWN_MS)
                            answerSeen = true
                        }
                    }
                    val face = Faces.of(answer != null, more, waitedForNext)
                    val density = LocalDensity.current
                    // From the top of the screen, so a card pushed up does not end at an edge below the status bar.
                    val top = ScreenInsets.statusBars.union(ScreenInsets.displayCutout).getTop(density) + BELOW_TOP
                    var height by remember { mutableIntStateOf(0) }
                    val scope = rememberCoroutineScope()
                    val lift = remember {
                        with(density) { Lift(scope, FAR.toPx(), FAST.toPx()) { shownId.value?.let { setAside(app, it) } == true } }
                    }
                    val hidden = requestId == hiddenId.value
                    var gone by remember { mutableStateOf(false) }
                    var noted by remember { mutableStateOf(false) }
                    LaunchedEffect(requestId, hidden) {
                        if (hidden) {
                            lift.away((height + top).toFloat())
                            gone = true
                            noted = leftBehind.value
                            delay(NOTE_SHOWN_MS)
                            noted = false
                        } else {
                            lift.reset()
                            gone = false
                            noted = false
                        }
                    }
                    val shown = remember { MutableTransitionState(false) }
                    shown.targetState = !(hidden && gone) && (pending != null || (answer != null && !answerSeen))
                    val island = rememberTransition(shown, label = "island")
                    val wide by island.animateFloat({ spring(0.74f, 280f) }, label = "wide") { if (it) 1f else 0.4f }
                    val tall by island.animateFloat({ spring(0.7f, 230f) }, label = "tall") { if (it) 1f else 0.1f }
                    val solid by island.animateFloat({ tween(150) }, label = "solid") { if (it) 1f else 0f }
                    // The system resizes a window in steps, so it takes all the room until the card inside rests.
                    var moving by remember { mutableStateOf(false) }
                    LaunchedEffect(Unit) {
                        snapshotFlow { height }.collectLatest {
                            delay(SETTLED_MS)
                            moving = false
                        }
                    }
                    val turned = LocalConfiguration.current
                    val room = with(density) { remember(turned) { betweenBars() }.toDp() }
                    Box(
                        Modifier
                            .padding(top = with(density) { top.toDp() })
                            .graphicsLayer {
                                translationY = lift.y * TRAILING
                                transformOrigin = TransformOrigin(0.5f, 0f)
                                scaleX = wide
                                scaleY = tall
                                alpha = solid
                            }
                            .fillMaxWidth()
                            .heightIn(min = if (moving) room else 0.dp, max = room),
                        contentAlignment = Alignment.TopCenter,
                    ) {
                        if (!(hidden && gone) && (island.currentState || island.targetState)) Surface(
                            modifier = Modifier
                                .onSizeChanged {
                                    if (height != 0 && height != it.height) moving = true
                                    height = it.height
                                }
                                .padding(12.dp)
                                .nestedScroll(lift)
                                .draggable(rememberDraggableState(lift::drag), Orientation.Vertical, onDragStopped = { lift.release(it) }),
                            shape = RoundedCornerShape(36.dp),
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            tonalElevation = 3.dp,
                        ) {
                            AnimatedContent(
                                targetState = Triple(requestId, face, answer),
                                contentAlignment = Alignment.Center,
                                // Asking and held are one card. Only the answer has another shape.
                                contentKey = { (_, face, _) -> face == Face.DONE },
                                transitionSpec = {
                                    val grow = spring<IntSize>(dampingRatio = 0.8f, stiffness = 400f)
                                    (fadeIn(tween(220, delayMillis = 120)) + scaleIn(tween(320, delayMillis = 100), initialScale = 0.8f)) togetherWith
                                        (fadeOut(tween(120)) + scaleOut(tween(160), targetScale = 0.94f)) using
                                        SizeTransform(clip = true) { _, _ -> grow }
                                },
                                label = "answer",
                            ) { (id, face, outcome) ->
                                val card = cards[id]
                                if (face == Face.DONE) {
                                    AnswerDone(approved = outcome == Outcome.APPROVED, bare = true)
                                } else if (card != null) {
                                    PromptCard(
                                        pending = card,
                                        busy = id in answering,
                                        onApprove = { batch ->
                                            startActivity(
                                                Intent(this@OverlayService, ConfirmActivity::class.java)
                                                    .putExtra(Notifier.EXTRA_REQUEST_ID, id)
                                                    .putExtra(Notifier.EXTRA_BATCH, batch)
                                                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                            )
                                        },
                                        onDeny = { why -> app.scope.launch { app.responder.deny(id, why) } },
                                        onLapse = { app.responder.lapse(id) },
                                        onTyping = ::takeKeyboard,
                                        undelivered = id in undelivered,
                                        bare = true,
                                        approved = face == Face.HELD,
                                        onHide = { setAside(app, id) },
                                    )
                                }
                            }
                        }
                    }
                    AnimatedVisibility(
                        visible = hidden && noted,
                        enter = slideInVertically { -it } + fadeIn(),
                        exit = slideOutVertically { -it } + fadeOut(),
                    ) {
                        Box(Modifier.fillMaxWidth().padding(top = with(density) { top.toDp() }), Alignment.TopCenter) {
                            HiddenNote(Modifier.padding(12.dp))
                        }
                    }
                }
            }
        }
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            PASSIVE,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            fitInsetsTypes = EDGES
            fitInsetsSides = WindowInsets.Side.all() and WindowInsets.Side.TOP.inv()
        }
        try {
            getSystemService(WindowManager::class.java).addView(card, params)
        } catch (_: RuntimeException) {
            return false
        }
        lifecycle.start()
        view = card
        owner = lifecycle
        return true
    }

    // The keyboard belongs to the app below, except while a reason is being typed.
    private fun takeKeyboard(typing: Boolean) {
        val card = view ?: return
        val params = card.layoutParams as WindowManager.LayoutParams
        val flags = if (typing) TYPING else PASSIVE
        if (params.flags == flags) return
        params.flags = flags
        params.fitInsetsTypes = EDGES or if (typing) WindowInsets.Type.ime() else 0
        getSystemService(WindowManager::class.java).runCatching { updateViewLayout(card, params) }
    }

    private fun betweenBars(): Int {
        val screen = getSystemService(WindowManager::class.java).currentWindowMetrics
        val bars = screen.windowInsets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        return screen.bounds.height() - bars.top - bars.bottom - BELOW_TOP
    }

    private suspend fun stopAndNotify(app: NodApplication, requestId: String) {
        close()
        app.inbox.pending(requestId)?.let(app.notifier::show)
    }

    // Takes the card away without an answer. The PC keeps waiting, and the notification stays.
    private fun setAside(app: NodApplication, requestId: String): Boolean {
        if (current != requestId) return false
        current = null
        watcher?.cancel()
        takeKeyboard(false)
        val pending = app.inbox.pending(requestId)
        leftBehind.value = pending != null && app.notifier.enabled()
        hiddenId.value = requestId
        app.notifier.hush()
        if (pending != null) {
            // The system posts it once more on letting go, so the service has to hold the right one before.
            stayWith(Notifier.id(requestId), app.notifier.request(pending, fullScreen = false, quiet = true, leftBehind = true))
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_DETACH)
        }
        main.launch {
            delay(ASIDE_MS)
            if (current == null) close()
        }
        return true
    }

    private fun detach() {
        watcher?.cancel()
        watcher = null
        shownId.value = null
        view?.let { getSystemService(WindowManager::class.java).runCatching { removeView(it) } }
        owner?.stop()
        view = null
        owner = null
    }

    private fun staysFor(app: NodApplication, requestId: String?): Long {
        val approved = app.responder.outcomes.value[requestId] == Outcome.APPROVED
        return Faces.staysFor(Faces.moreExpected(requestId in offered, approved, requestId in app.approvedAll))
    }

    private fun closeSoon(requestId: String? = current, answerShownMs: Long = Faces.ANSWER_SHOWN_MS) {
        if (view == null) return close()
        main.launch {
            delay(answerShownMs + EXIT_MS)
            if (current == requestId) close()
        }
    }

    private fun close() {
        detach()
        current = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        detach()
        current = null
        main.cancel()
        super.onDestroy()
    }
}
