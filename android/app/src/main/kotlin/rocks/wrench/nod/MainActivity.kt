package rocks.wrench.nod

import android.Manifest
import android.app.AppOpsManager
import android.content.Intent
import android.content.pm.PackageManager
import android.media.RingtoneManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings as SystemSettings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MediumFlexibleTopAppBar
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.rememberTopAppBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import rocks.wrench.nod.linking.LinkState
import rocks.wrench.nod.overlay.OverlayService
import rocks.wrench.nod.push.Notifier
import rocks.wrench.nod.push.Tone
import rocks.wrench.nod.requests.liveFirst
import rocks.wrench.nod.store.HistoryEntry
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.ui.ActionRow
import rocks.wrench.nod.ui.Appearing
import rocks.wrench.nod.ui.BatchCard
import rocks.wrench.nod.ui.BuzzRow
import rocks.wrench.nod.ui.ClearHistory
import rocks.wrench.nod.ui.Confirm
import rocks.wrench.nod.ui.Details
import rocks.wrench.nod.ui.Format
import rocks.wrench.nod.ui.HistoryRow
import rocks.wrench.nod.ui.Licences
import rocks.wrench.nod.ui.LinkSheet
import rocks.wrench.nod.ui.MainViewModel
import rocks.wrench.nod.ui.NoRequests
import rocks.wrench.nod.ui.NoticeDialog
import rocks.wrench.nod.ui.Onboarding
import rocks.wrench.nod.ui.PromptCard
import rocks.wrench.nod.ui.QrCamera
import rocks.wrench.nod.ui.Ready
import rocks.wrench.nod.ui.SectionLabel
import rocks.wrench.nod.ui.Segment
import rocks.wrench.nod.ui.Segments
import rocks.wrench.nod.ui.SwitchRow
import rocks.wrench.nod.ui.Unlinked
import rocks.wrench.nod.ui.UpdateCard
import rocks.wrench.nod.ui.Warning
import rocks.wrench.nod.ui.answer
import rocks.wrench.nod.ui.confirmThen
import rocks.wrench.nod.ui.theme.NodTheme

private enum class Screen(val title: String) { HOME("Nod"), HISTORY("History"), SETTINGS("Settings") }

private const val RECENT = 5
private const val LINKED_SHOWN_MS = 900L
private const val CARD_SHARE = 0.8f

class MainActivity : FragmentActivity() {
    private val model: MainViewModel by viewModels()
    private val debugLink = mutableStateOf<String?>(null)
    private val appOps by lazy { getSystemService(AppOpsManager::class.java) }

    // Android stays in its settings after the switch, so Nod comes back by itself.
    private val overlaySwitched = AppOpsManager.OnOpChangedListener { _, _ ->
        if (SystemSettings.canDrawOverlays(this)) {
            startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP))
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) takeLink(intent)
        setContent { NodTheme { App() } }
    }

    override fun onResume() {
        super.onResume()
        appOps.stopWatchingMode(overlaySwitched)
    }

    override fun onDestroy() {
        appOps.stopWatchingMode(overlaySwitched)
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeLink(intent)
    }

    // Linking from an address exists only so a debug build can be linked without the camera.
    private fun takeLink(intent: Intent?) {
        val link = intent?.dataString ?: return
        if (BuildConfig.DEBUG && link.startsWith("nod://link?")) debugLink.value = link
    }

    private fun cameraAllowed() = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    private fun openRequestChannel() = startActivity(
        Intent(SystemSettings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
            .putExtra(SystemSettings.EXTRA_APP_PACKAGE, packageName)
            .putExtra(SystemSettings.EXTRA_CHANNEL_ID, Notifier.REQUESTS),
    )

    private fun tonePicker(tone: Tone) = Intent(RingtoneManager.ACTION_RINGTONE_PICKER)
        .putExtra(RingtoneManager.EXTRA_RINGTONE_TITLE, "Tone")
        .putExtra(RingtoneManager.EXTRA_RINGTONE_TYPE, RingtoneManager.TYPE_NOTIFICATION)
        .putExtra(RingtoneManager.EXTRA_RINGTONE_DEFAULT_URI, SystemSettings.System.DEFAULT_NOTIFICATION_URI)
        .putExtra(RingtoneManager.EXTRA_RINGTONE_EXISTING_URI, tone.uri)

    private fun allowOverlay() {
        model.setOverlay(true)
        if (!SystemSettings.canDrawOverlays(this)) {
            appOps.startWatchingMode(AppOpsManager.OPSTR_SYSTEM_ALERT_WINDOW, packageName, overlaySwitched)
            startActivity(Intent(SystemSettings.ACTION_MANAGE_OVERLAY_PERMISSION, "package:$packageName".toUri()))
        }
    }

    @OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
    @Composable
    private fun App() {
        var screen by rememberSaveable { mutableStateOf(Screen.HOME) }
        var linkSheet by rememberSaveable { mutableStateOf(false) }
        var details by remember { mutableStateOf<HistoryEntry?>(null) }
        var refresh by remember { mutableIntStateOf(0) }
        val links by model.links.collectAsState()
        val linkState by model.linkState.collectAsState()
        val app = model.app
        val scope = rememberCoroutineScope()
        val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)

        LifecycleResumeEffect(Unit) {
            app.mainScreenShowing = true
            OverlayService.stepAside(this@MainActivity)
            model.keepUp()
            refresh++
            onPauseOrDispose { app.mainScreenShowing = false }
        }

        val question by app.updater.question.collectAsState()
        LifecycleResumeEffect(question) {
            question?.let {
                app.updater.question.value = null
                startActivity(it)
            }
            onPauseOrDispose {}
        }

        val askNotifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { refresh++ }
        val requestNotifications = {
            if (Build.VERSION.SDK_INT >= 33 && !app.notifier.hasNotificationPermission()) {
                askNotifications.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }

        var cameraBlocked by rememberSaveable { mutableStateOf(false) }
        val canScan = remember(refresh) { cameraAllowed() }
        val askCamera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            cameraBlocked = !granted && !shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)
            refresh++
        }
        val openScanner = {
            linkSheet = true
            if (!cameraAllowed()) askCamera.launch(Manifest.permission.CAMERA)
        }
        val closeScanner: () -> Unit = {
            model.stopLinking()
            scope.launch { sheet.hide() }.invokeOnCompletion { linkSheet = false }
        }

        LaunchedEffect(debugLink.value) {
            debugLink.value?.let {
                model.finishOnboarding()
                linkSheet = true
                model.startLinking(it)
                debugLink.value = null
            }
        }
        val justLinked = linkState is LinkState.Linked
        LaunchedEffect(justLinked) {
            if (justLinked) {
                screen = Screen.HOME
                delay(LINKED_SHOWN_MS)
                sheet.hide()
                linkSheet = false
                requestNotifications()
                // Last, because it changes what restarts this block.
                model.stopLinking()
            }
        }
        val waiting by model.waiting.collectAsState()
        LaunchedEffect(waiting.lastOrNull()?.id) { if (waiting.isNotEmpty()) details = null }
        BackHandler(enabled = screen != Screen.HOME) { screen = Screen.HOME }

        val onboarded by model.onboarded.collectAsState()
        val overlay by model.overlay.collectAsState()
        val spatial = MaterialTheme.motionScheme.defaultSpatialSpec<IntOffset>()
        val effects = MaterialTheme.motionScheme.defaultEffectsSpec<Float>()
        val scrolls = mapOf(
            Screen.HOME to rememberScrollState(),
            Screen.HISTORY to rememberScrollState(),
            Screen.SETTINGS to rememberScrollState(),
        )
        val bar = rememberTopAppBarState()
        val scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior(
            state = bar,
            canScroll = {
                val page = scrolls.getValue(screen)
                page.canScrollForward || page.canScrollBackward || bar.collapsedFraction > 0f
            },
        )
        LaunchedEffect(screen) {
            bar.heightOffset = 0f
            bar.contentOffset = 0f
            if (screen != Screen.HOME) scrolls.getValue(screen).scrollTo(0)
        }

        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
            // Null while the saved choice is still being read, so the welcome never flashes by.
            val welcome = onboarded == false && links.isEmpty()
            if (onboarded == null) return@Surface
            AnimatedContent(
                targetState = welcome,
                transitionSpec = { fadeIn(effects) + scaleIn(initialScale = 0.96f) togetherWith fadeOut(effects) },
                label = "welcome",
            ) { showWelcome ->
                if (showWelcome) {
                    val overlayAllowed = remember(refresh) { SystemSettings.canDrawOverlays(this@MainActivity) }
                    Onboarding(
                        notificationsAllowed = remember(refresh) { app.notifier.hasNotificationPermission() },
                        overlayOn = overlay && overlayAllowed,
                        onOverlay = ::allowOverlay,
                        onDone = model::finishOnboarding,
                    )
                    return@AnimatedContent
                }
                Scaffold(
                    modifier = Modifier.nestedScroll(scroll.nestedScrollConnection),
                    topBar = {
                        MediumFlexibleTopAppBar(
                            title = { Text(screen.title, fontWeight = FontWeight.SemiBold) },
                            navigationIcon = {
                                if (screen != Screen.HOME) {
                                    IconButton(onClick = { screen = Screen.HOME }, modifier = Modifier.testTag("back")) {
                                        Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back")
                                    }
                                }
                            },
                            actions = {
                                if (screen == Screen.HOME) {
                                    IconButton(onClick = { screen = Screen.SETTINGS }, modifier = Modifier.testTag("settings")) {
                                        Icon(painterResource(R.drawable.ic_settings), contentDescription = "Settings")
                                    }
                                }
                            },
                            scrollBehavior = scroll,
                        )
                    },
                ) { bars ->
                    AnimatedContent(
                        targetState = screen,
                        modifier = Modifier.padding(bars).consumeWindowInsets(bars).imePadding(),
                        transitionSpec = {
                            val forward = targetState != Screen.HOME
                            val from: (Int) -> Int = { width -> if (forward) width / 4 else -width / 4 }
                            (slideInHorizontally(spatial, from) + fadeIn(effects)) togetherWith
                                (slideOutHorizontally(spatial) { width -> -from(width) } + fadeOut(effects))
                        },
                        label = "screen",
                    ) { shown ->
                        Column(
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(scrolls.getValue(shown))
                                .padding(horizontal = 16.dp)
                                .padding(top = 8.dp, bottom = 24.dp),
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Requests()
                            when (shown) {
                                Screen.HOME -> Home(
                                    refresh,
                                    askNotifications = requestNotifications,
                                    onScan = openScanner,
                                    seeAll = { screen = Screen.HISTORY },
                                    onOpen = { details = it },
                                )
                                Screen.HISTORY -> HistoryList(onOpen = { details = it })
                                Screen.SETTINGS -> SettingsList(refresh, links, onScan = openScanner, home = { screen = Screen.HOME })
                            }
                        }
                    }
                }
            }

            details?.let { Details(it) { details = null } }

            val unlinkedBy by app.unlinkedBy.collectAsState()
            unlinkedBy?.let { pc ->
                NoticeDialog(
                    icon = R.drawable.ic_link_off,
                    title = "$pc unlinked this phone",
                    body = "It can no longer ask you to sign.",
                    action = "OK",
                    tag = "unlinked-by-pc",
                    onAction = { app.unlinkedBy.value = null },
                )
            }

            val trouble by app.updater.trouble.collectAsState()
            trouble?.let {
                NoticeDialog(R.drawable.ic_update, it.title, it.body, "OK", "update-trouble", { app.updater.trouble.value = null })
            }

            val keyLost by app.signingKeyLost.collectAsState()
            if (keyLost) {
                NoticeDialog(
                    icon = R.drawable.ic_lock,
                    title = "This phone's key is gone",
                    body = "Android deletes it when the screen lock is removed. Set a lock, then link your PC again.",
                    action = "Unlink",
                    tag = "key-lost",
                    onAction = model::unlinkAll,
                    onDismiss = {},
                )
            }

            if (linkSheet) {
                ModalBottomSheet(
                    onDismissRequest = {
                        model.stopLinking()
                        linkSheet = false
                    },
                    sheetState = sheet,
                ) {
                    LinkSheet(state = linkState, onStop = closeScanner, onRetry = model::stopLinking) {
                        if (canScan) {
                            QrCamera(onCode = model::startLinking, modifier = Modifier.fillMaxSize())
                        } else {
                            CameraNeeded(cameraBlocked) {
                                if (cameraBlocked) {
                                    startActivity(Intent(SystemSettings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))
                                } else {
                                    askCamera.launch(Manifest.permission.CAMERA)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    @Composable
    private fun CameraNeeded(blocked: Boolean, onAllow: () -> Unit) {
        Column(
            Modifier.padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(
                painterResource(R.drawable.ic_no_camera),
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(40.dp),
            )
            Text(
                if (blocked) "Camera access is off for Nod." else "Nod needs the camera to scan the code.",
                style = MaterialTheme.typography.bodyLarge,
                textAlign = TextAlign.Center,
            )
            FilledTonalButton(onClick = onAllow, modifier = Modifier.testTag("allow-camera")) {
                Text(if (blocked) "Open settings" else "Allow camera")
            }
        }
    }

    @OptIn(ExperimentalMaterial3ExpressiveApi::class)
    @Composable
    private fun Requests() {
        val app = model.app
        val all by model.waiting.collectAsState()
        val answering by app.inbox.answering.collectAsState()
        val undelivered by app.responder.undelivered.collectAsState()
        if (all.isEmpty()) return
        val waiting = all.liveFirst(app.clock.now())
        val first = waiting.first()
        // In the background it would claim the request and open a sheet nobody can see.
        val state by lifecycle.currentStateFlow.collectAsState()
        val inFront = state.isAtLeast(Lifecycle.State.RESUMED)
        LaunchedEffect(first.id, inFront) {
            if (inFront && app.askAtOnce(first.id)) answer(first, true)
        }
        // This page scrolls without an end, and a card that scrolls by itself needs one.
        val room = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * CARD_SHARE).toDp() }
        Column(
            Modifier.animateContentSize(MaterialTheme.motionScheme.defaultSpatialSpec<IntSize>()),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            for (pending in waiting) {
                val id = pending.id
                key(id) {
                    Appearing {
                        PromptCard(
                            pending = pending,
                            busy = id in answering,
                            onApprove = { batch -> answer(pending, true, batch) },
                            onDeny = { why -> answer(pending, false, why = why) },
                            onLapse = { app.responder.lapse(id) },
                            modifier = Modifier.heightIn(max = room),
                            undelivered = id in undelivered,
                        )
                    }
                }
            }
        }
    }

    @OptIn(ExperimentalMaterial3ExpressiveApi::class)
    @Composable
    private fun Home(refresh: Int, askNotifications: () -> Unit, onScan: () -> Unit, seeAll: () -> Unit, onOpen: (HistoryEntry) -> Unit) {
        val app = model.app
        val links by model.links.collectAsState()
        val batches by model.batches.collectAsState()
        val update by model.updater.state.collectAsState()
        val history by model.history.collectAsState()
        val notificationsOn = remember(refresh) { app.notifier.enabled() && app.notifier.hasNotificationPermission() }
        val hiddenNow = remember(refresh) { app.notifier.hiddenNow() }

        var lastLinks by remember { mutableStateOf(links) }
        if (links.isNotEmpty()) lastLinks = links
        val effects = MaterialTheme.motionScheme.defaultEffectsSpec<Float>()
        AnimatedContent(
            targetState = links.isNotEmpty(),
            transitionSpec = {
                (fadeIn(effects) + scaleIn(effects, initialScale = 0.94f)) togetherWith (fadeOut(effects) + scaleOut(effects, targetScale = 0.94f))
            },
            label = "linked",
        ) { isLinked ->
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (!isLinked) {
                    Unlinked(onScan = onScan)
                    return@Column
                }
                when {
                    !notificationsOn -> Warning("Notifications are off", "Nod cannot ask you without them.", "Turn on", "notifications-off") {
                        if (Build.VERSION.SDK_INT >= 33 && !app.notifier.hasNotificationPermission()) {
                            askNotifications()
                        } else {
                            startActivity(
                                Intent(SystemSettings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(SystemSettings.EXTRA_APP_PACKAGE, packageName),
                            )
                        }
                    }
                    hiddenNow -> Warning(
                        "Do Not Disturb hides requests",
                        "Turn on Override Do Not Disturb to see them.",
                        "Open setting",
                        "hidden-by-quiet",
                        onAction = ::openRequestChannel,
                    )
                    else -> Ready(lastLinks)
                }
                UpdateCard(update, model.updater::get)
                for (link in lastLinks) {
                    batches[link.id]?.let { BatchCard(link.pc, it) { model.stopBatch(link.id) } }
                }

                SectionLabel("Recent")
                val more = history.size > RECENT
                val rows = history.take(RECENT)
                val count = rows.size + if (more) 1 else 0
                val now = System.currentTimeMillis()
                Segments {
                    if (rows.isEmpty()) NoRequests()
                    rows.forEachIndexed { index, entry -> Segment(index, count, { onOpen(entry) }) { HistoryRow(entry, now) } }
                    if (more) ActionRow(count - 1, count, "Show all", null, tag = "show-more", onClick = seeAll)
                }
            }
        }
    }

    @Composable
    private fun HistoryList(onOpen: (HistoryEntry) -> Unit) {
        val history by model.history.collectAsState()
        val now = System.currentTimeMillis()
        Segments {
            if (history.isEmpty()) NoRequests()
            history.forEachIndexed { index, entry -> Segment(index, history.size, { onOpen(entry) }) { HistoryRow(entry, now) } }
        }
        if (history.isNotEmpty()) ClearHistory(model::clearHistory)
    }

    @Composable
    private fun SettingsList(refresh: Int, links: List<Link>, onScan: () -> Unit, home: () -> Unit) {
        val app = model.app
        val screenLock by model.allowScreenLock.collectAsState()
        val askAtOnce by model.askAtOnce.collectAsState()
        val overlay by model.overlay.collectAsState()
        val overlayAllowed = remember(refresh) { SystemSettings.canDrawOverlays(this) }
        val lockPromptBlocked = remember(refresh) { !app.notifier.canUseFullScreen() } && Build.VERSION.SDK_INT >= 34
        val quietHides = remember(refresh) { !app.notifier.letThroughQuiet() }
        val buzz by model.buzz.collectAsState()
        val tone by model.tone.collectAsState()
        val update by model.updater.state.collectAsState()
        val toneTitle by produceState("", tone) { value = withContext(Dispatchers.IO) { tone.title(app) } }
        val pickTone = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { picked ->
            if (picked.resultCode == RESULT_OK) {
                val uri = picked.data?.let { IntentCompat.getParcelableExtra(it, RingtoneManager.EXTRA_RINGTONE_PICKED_URI, Uri::class.java) }
                model.setTone(Tone(uri))
            }
        }
        var unlinking by remember { mutableStateOf<Link?>(null) }
        var confirmStartOver by remember { mutableStateOf(false) }
        var licences by rememberSaveable { mutableStateOf(false) }

        SectionLabel("Approving")
        Segments {
            SwitchRow(0, 2, "Instant fingerprint", "Ask for it as soon as a request appears.", askAtOnce, "set-ask-at-once") { on ->
                if (on) confirmThen("Open the fingerprint check without a tap?") { model.setAskAtOnce(true) } else model.setAskAtOnce(false)
            }
            SwitchRow(1, 2, "Allow screen lock", "Approve with your PIN or pattern too.", screenLock, "set-screen-lock") { on ->
                if (on) confirmThen("Allow the screen lock instead of a fingerprint?") { model.setAllowScreenLock(true) } else model.setAllowScreenLock(false)
            }
        }

        SectionLabel("Showing a request")
        val showing = 1 + listOf(lockPromptBlocked, quietHides).count { it }
        Segments {
            SwitchRow(0, showing, "Show over other apps", "Requests appear as a floating card.", overlay && overlayAllowed, "set-overlay") { on ->
                if (on) allowOverlay() else model.setOverlay(false)
            }
            if (lockPromptBlocked) {
                ActionRow(1, showing, "Show on the lock screen", "Android has to allow it first.", "allow-full-screen") {
                    startActivity(Intent(SystemSettings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, "package:$packageName".toUri()))
                }
            }
            if (quietHides) {
                ActionRow(
                    showing - 1,
                    showing,
                    "Show in Do Not Disturb",
                    "Turn on Override Do Not Disturb.",
                    "allow-quiet",
                    onClick = ::openRequestChannel,
                )
            }
        }

        SectionLabel("Sound and vibration")
        Segments {
            BuzzRow(0, 2, buzz, model::setBuzz)
            ActionRow(1, 2, "Tone", toneTitle, "set-tone") { pickTone.launch(tonePicker(tone)) }
        }

        SectionLabel("Linked PCs")
        Segments {
            val count = links.size + 1
            links.forEachIndexed { index, link ->
                ActionRow(index, count, link.pc, "Since ${Format.date(link.linkedAt)}", "unlink-$index", R.drawable.ic_link_off, "Unlink") {
                    unlinking = link
                }
            }
            val more = if (links.isEmpty()) "Link a PC" else "Link another PC"
            ActionRow(links.size, count, more, null, "link-more", R.drawable.ic_qr_code_scanner, onClick = onScan)
        }

        SectionLabel("This phone")
        Segments {
            ActionRow(0, 1, "Start over", "Erase this phone's keys, links and settings.", "start-over") { confirmStartOver = true }
        }

        SectionLabel("About")
        Segments {
            ActionRow(0, 2, "Updates", Format.update(update), "updates", R.drawable.ic_update) {
                model.updater.look(asked = true)
                model.updater.get()
            }
            ActionRow(1, 2, "Nod ${BuildConfig.VERSION_NAME}", "Licences", "licences") { licences = true }
        }

        if (licences) Licences { licences = false }
        unlinking?.let { link ->
            Confirm("Unlink ${link.pc}?", "It can no longer ask you to sign.", "Unlink", "unlink-confirm", { unlinking = null }) {
                model.unlink(link.id)
            }
        }
        if (confirmStartOver) {
            Confirm(
                "Start over?",
                "Every PC is unlinked, and this phone's keys, history and settings are erased.",
                "Start over",
                "start-over-confirm",
                { confirmStartOver = false },
            ) {
                model.startOver()
                home()
            }
        }
    }
}
