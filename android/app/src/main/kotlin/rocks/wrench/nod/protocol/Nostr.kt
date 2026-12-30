package rocks.wrench.nod.protocol

import java.util.Base64
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonArray
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.putJsonArray

// The little of Nostr that Nod needs. Relays carry sealed bytes and are not trusted.
object Nostr {
    const val PASSING = 24641

    const val KEPT = 30078
    private const val KEPT_NAME = "nod"
    const val MAX_RELAYS = 8

    private val json = Json { ignoreUnknownKeys = true }

    @Serializable
    data class Event(
        val id: String,
        val pubkey: String,
        @SerialName("created_at") val createdAt: Long,
        val kind: Int,
        val tags: List<List<String>>,
        val content: String,
        val sig: String,
    ) {
        fun body(): ByteArray =
            try {
                Base64.getDecoder().decode(content)
            } catch (_: IllegalArgumentException) {
                throw Malformed("not a Nod message")
            }

        fun isFor(address: ByteArray) = tags.any { it.size > 1 && it[0] == "p" && it[1] == hex(address) }
    }

    sealed interface Heard {
        data class Got(val event: Event) : Heard

        data object Ready : Heard

        data class Taken(val id: String, val ok: Boolean) : Heard

        data object Closed : Heard

        data object Other : Heard
    }

    private fun finish(key: Schnorr.Key, kind: Int, tag: List<String>, body: ByteArray, now: Long, aux: ByteArray): Event {
        val public = hex(key.public)
        val content = Base64.getEncoder().encodeToString(body)
        val text = buildJsonArray {
            add(0)
            add(public)
            add(now)
            add(kind)
            addJsonArray { addJsonArray { tag.forEach { add(it) } } }
            add(content)
        }
        val id = sha256(text.toString().toByteArray())
        return Event(hex(id), public, now, kind, listOf(tag), content, hex(key.sign(id, aux)))
    }

    fun toAddress(
        address: ByteArray,
        body: ByteArray,
        now: Long,
        key: Schnorr.Key = Schnorr.Key.generate(),
        aux: ByteArray = randomBytes(32),
    ): Event = finish(key, PASSING, listOf("p", hex(address)), body, now, aux)

    fun kept(key: Schnorr.Key, body: ByteArray, now: Long, aux: ByteArray = randomBytes(32)): Event =
        finish(key, KEPT, listOf("d", KEPT_NAME), body, now, aux)

    fun publish(event: Event): String =
        buildJsonArray {
            add("EVENT")
            add(json.encodeToJsonElement(Event.serializer(), event))
        }.toString()

    fun listen(name: String, address: ByteArray): String =
        buildJsonArray {
            add("REQ")
            add(name)
            addJsonObject {
                putJsonArray("kinds") { add(PASSING) }
                putJsonArray("#p") { add(hex(address)) }
            }
        }.toString()

    fun hear(text: String): Heard {
        val parts = try {
            json.parseToJsonElement(text) as? JsonArray
        } catch (_: SerializationException) {
            null
        } ?: return Heard.Other
        fun word(at: Int) = (parts.getOrNull(at) as? JsonPrimitive)?.contentOrNull
        return when (word(0)) {
            "EVENT" -> try {
                Heard.Got(json.decodeFromJsonElement(Event.serializer(), parts[2]))
            } catch (_: RuntimeException) {
                Heard.Other
            }
            "EOSE" -> Heard.Ready
            "CLOSED" -> Heard.Closed
            "OK" -> {
                val ok = (parts.getOrNull(2) as? JsonPrimitive)?.booleanOrNull
                word(1)?.takeIf { ok != null }?.let { Heard.Taken(it, ok == true) } ?: Heard.Other
            }
            else -> Heard.Other
        }
    }

    // Plain ws:// is only for a relay on this same machine, which on a phone means a test.
    fun relayAddress(text: String): String {
        val bad = Malformed("that is not a relay address")
        val clean = text.trim().trimEnd('/')
        val secure = !clean.startsWith("ws://")
        val rest = clean.removePrefix("wss://").removePrefix("ws://")
        val host = rest.split('/', ':').first()
        val fits = rest.length in 1..200 &&
            "://" !in rest &&
            rest.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "-._:/~%" }
        if (!fits || host.isEmpty()) throw bad
        if (if (secure) '.' !in host else host != "127.0.0.1" && host != "localhost") throw bad
        return (if (secure) "wss://" else "ws://") + rest
    }
}
