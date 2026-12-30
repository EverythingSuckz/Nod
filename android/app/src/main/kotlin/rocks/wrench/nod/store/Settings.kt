package rocks.wrench.nod.store

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import rocks.wrench.nod.push.Buzz
import rocks.wrench.nod.push.Tone

private val Context.settingsStore: DataStore<Preferences> by preferencesDataStore("settings")

class Settings(context: Context) {
    private val store = context.applicationContext.settingsStore

    private object Keys {
        val screenLock = booleanPreferencesKey("allow_screen_lock")
        val overlay = booleanPreferencesKey("overlay")
        val askAtOnce = booleanPreferencesKey("ask_at_once")
        val buzz = stringPreferencesKey("vibration")
        val tone = stringPreferencesKey("tone")
        val onboarded = booleanPreferencesKey("onboarded")
        val renewedAt = longPreferencesKey("addresses_renewed_at")
    }

    val onboarded: Flow<Boolean> = store.data.map { it[Keys.onboarded] ?: false }
    suspend fun setOnboarded() = store.edit { it[Keys.onboarded] = true }

    val allowScreenLock: Flow<Boolean> = store.data.map { it[Keys.screenLock] ?: false }
    suspend fun setAllowScreenLock(on: Boolean) = store.edit { it[Keys.screenLock] = on }

    val overlay: Flow<Boolean> = store.data.map { it[Keys.overlay] ?: false }
    suspend fun setOverlay(on: Boolean) = store.edit { it[Keys.overlay] = on }

    val askAtOnce: Flow<Boolean> = store.data.map { it[Keys.askAtOnce] ?: false }
    suspend fun setAskAtOnce(on: Boolean) = store.edit { it[Keys.askAtOnce] = on }

    val buzz: Flow<Buzz> = store.data.map { Buzz.named(it[Keys.buzz]) }
    suspend fun setBuzz(buzz: Buzz) = store.edit { it[Keys.buzz] = buzz.name }

    val tone: Flow<Tone> = store.data.map { Tone.of(it[Keys.tone]) }
    suspend fun setTone(tone: Tone) = store.edit { it[Keys.tone] = tone.saved() }

    suspend fun renewedAt(): Long = store.data.first()[Keys.renewedAt] ?: 0
    suspend fun setRenewedAt(at: Long) = store.edit { it[Keys.renewedAt] = at }

    suspend fun reset() = store.edit { it.clear() }
}
