package rocks.wrench.nod.ui

import android.app.Application
import android.content.Context
import android.os.Build
import android.provider.Settings
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import rocks.wrench.nod.NodApplication
import rocks.wrench.nod.linking.LinkState
import rocks.wrench.nod.push.Buzz
import rocks.wrench.nod.push.Tone
import rocks.wrench.nod.store.HistoryEntry
import rocks.wrench.nod.store.Link
import rocks.wrench.nod.store.PhoneKeys

private fun phoneName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf(String::isNotBlank)
        ?: Build.MODEL ?: "Android phone"

class MainViewModel(application: Application) : AndroidViewModel(application) {
    val app = application as NodApplication
    private val eager = SharingStarted.Eagerly

    private fun linked(all: List<Link>) = all.filter { it.confirmed }
    val links: StateFlow<List<Link>> =
        app.links.links.map(::linked).stateIn(viewModelScope, eager, linked(app.links.links.value))
    val waiting = app.inbox.waiting
    val batches = app.inbox.batches
    val allowScreenLock = app.settings.allowScreenLock.stateIn(viewModelScope, eager, false)
    val overlay = app.settings.overlay.stateIn(viewModelScope, eager, false)
    val askAtOnce = app.settings.askAtOnce.stateIn(viewModelScope, eager, false)
    val buzz = app.settings.buzz.stateIn(viewModelScope, eager, Buzz.DEFAULT)
    val tone = app.settings.tone.stateIn(viewModelScope, eager, Tone.of(null))
    val history: StateFlow<List<HistoryEntry>> =
        app.responder.recorded.map { app.history.all() }.flowOn(Dispatchers.IO).stateIn(viewModelScope, eager, emptyList())

    val onboarded: StateFlow<Boolean?> = app.settings.onboarded.map<Boolean, Boolean?> { it }.stateIn(viewModelScope, eager, null)
    fun finishOnboarding() = viewModelScope.launch { app.settings.setOnboarded() }

    private val linking = app.linking(phoneName(application))
    private var attempt: Job? = null
    val linkState: StateFlow<LinkState> = linking.state

    fun startLinking(code: String) {
        if (attempt?.isActive == true) return
        attempt = viewModelScope.launch(Dispatchers.IO) { linking.run(code) }
    }

    fun stopLinking() {
        attempt?.cancel()
        linking.reset()
    }

    fun unlink(id: String) {
        viewModelScope.launch(Dispatchers.IO) { app.keeper.unlink(id) }
    }

    fun unlinkAll() {
        viewModelScope.launch(Dispatchers.IO) {
            app.links.links.value.forEach { app.keeper.unlink(it.id) }
            PhoneKeys.forgetSigning()
            app.signingKeyLost.value = false
        }
    }

    fun startOver() {
        stopLinking()
        unlinkAll()
        viewModelScope.launch(Dispatchers.IO) {
            app.unlinkedBy.value = null
            app.settings.reset()
        }
        clearHistory()
    }

    val updater = app.updater

    fun keepUp() {
        updater.look(asked = false)
        viewModelScope.launch(Dispatchers.IO) {
            app.responder.sweep()
            app.keepUp()
        }
    }

    fun stopBatch(id: String) = app.responder.stopBatch(id)

    fun setAllowScreenLock(on: Boolean) = viewModelScope.launch { app.settings.setAllowScreenLock(on) }
    fun setAskAtOnce(on: Boolean) = viewModelScope.launch { app.settings.setAskAtOnce(on) }
    fun setOverlay(on: Boolean) = viewModelScope.launch { app.settings.setOverlay(on) }

    fun setTone(tone: Tone) = viewModelScope.launch { app.settings.setTone(tone) }
    fun setBuzz(buzz: Buzz) {
        app.notifier.tryOut(buzz)
        viewModelScope.launch { app.settings.setBuzz(buzz) }
    }

    fun clearHistory() {
        app.history.clear()
        app.responder.recorded.value += 1
    }
}
