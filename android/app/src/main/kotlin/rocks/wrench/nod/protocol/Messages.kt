package rocks.wrench.nod.protocol

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

@Serializable
data class Push(
    @SerialName("u") val endpoint: String,
    @SerialName("k") val key: Bytes,
    @SerialName("a") val auth: Bytes,
) {
    fun check() {
        if (key.raw.size != POINT_SIZE || auth.raw.size != 16) throw Malformed("the push address is malformed")
        WebPush.origin(endpoint)
    }
}

@Serializable
data class FileChange(val path: String, val added: Long? = null, val removed: Long? = null)

private fun changes(files: List<String>, lines: List<List<Long>>) =
    files.mapIndexed { at, path -> FileChange(path, lines.getOrNull(at)?.getOrNull(0), lines.getOrNull(at)?.getOrNull(1)) }

// The first of some files worth a warning, and how many there are.
@Serializable
data class Flagged(val file: String, val count: Long)

@Serializable
enum class How {
    @SerialName("received")
    RECEIVED,

    @SerialName("elsewhere")
    ELSEWHERE,

    @SerialName("denied")
    DENIED,

    @SerialName("gone")
    GONE,
}

@Serializable
enum class WhichKey {
    @SerialName("sign")
    SIGN,

    @SerialName("batch")
    BATCH,
}

@Serializable
sealed interface ToPhone {
    @Serializable
    @SerialName("linked")
    data class Linked(val pc: String, val relays: List<String>) : ToPhone

    // The commit follows, unless `big`. The facts are only what the PC says about it.
    @Serializable
    @SerialName("request")
    data class Request(
        val id: Bytes,
        val at: Long,
        val ttl: Long,
        val pc: String,
        val by: String? = null,
        val repo: String? = null,
        val branch: String? = null,
        val files: List<String> = emptyList(),
        val lines: List<List<Long>> = emptyList(),
        val changed: List<Long>? = null,
        val bare: Boolean = false,
        // Files that may hold a secret, and ones that change what GitHub runs.
        val secret: Flagged? = null,
        val workflow: Flagged? = null,
        val reply: Bytes,
        val moz: Push? = null,
        val relays: List<String>,
        val offer: Offer? = null,
        val test: Boolean = false,
        val big: Boolean = false,
    ) : ToPhone {
        val changes: List<FileChange> get() = changes(files, lines)

        // The push had no room for every file.
        val isCut: Boolean get() = files.size < (changed?.get(0) ?: 0)

        // Whether the PC could still be waiting, allowing for clocks that disagree.
        fun isCurrent(now: Long) = now <= at + ttl + CLOCK_SLACK_SECS && at <= now + CLOCK_SLACK_SECS

        internal fun check() {
            val fits = id.raw.size == 16 && reply.raw.size == 32 && ttl in 1..3600 && at in 0..Int.MAX_VALUE * 4L &&
                changed?.size in listOf(null, 3) && relays.size <= Nostr.MAX_RELAYS
            if (!fits) throw Malformed("the message is malformed")
        }
    }

    @Serializable
    @SerialName("object")
    data class Whole(val id: Bytes, val files: List<String> = emptyList(), val lines: List<List<Long>> = emptyList()) : ToPhone {
        val changes: List<FileChange> get() = changes(files, lines)
    }

    @Serializable
    @SerialName("done")
    data class Done(val id: Bytes, val how: How) : ToPhone

    @Serializable
    @SerialName("unlinked")
    data object Unlinked : ToPhone
}

@Serializable
sealed interface ToPc {
    @Serializable
    @SerialName("seen")
    data class Seen(val id: Bytes, val listen: Bytes, val want: Boolean = false) : ToPc

    @Serializable
    @SerialName("answer")
    data class Answer(
        val id: Bytes,
        val yes: Boolean,
        val key: WhichKey,
        val batch: Boolean = false,
        val why: String? = null,
    ) : ToPc

    @Serializable
    @SerialName("card")
    data class Card(val at: Long, val push: Push) : ToPc

    @Serializable
    @SerialName("unlinked")
    data class Unlinked(val at: Long) : ToPc
}

const val CLOCK_SLACK_SECS = 300L

object Messages {
    private val TO_PHONE = "nod/2 pc to phone".toByteArray()
    private val TO_PC = "nod/2 phone to pc".toByteArray()
    private val NONE = ByteArray(0)

    val json = Json {
        ignoreUnknownKeys = true
        classDiscriminator = "t"
    }

    // A two-byte length, the message as JSON, then whatever bytes go with it.
    fun <T> frame(how: KSerializer<T>, message: T, attached: ByteArray = NONE): ByteArray {
        val text = json.encodeToString(how, message).toByteArray()
        if (text.size > 0xffff) throw Malformed("the message is too long")
        return concat(byteArrayOf((text.size ushr 8).toByte(), text.size.toByte()), text, attached)
    }

    fun <T> unframe(how: KSerializer<T>, bytes: ByteArray): Pair<T, ByteArray> {
        val bad = Malformed("the message is malformed")
        if (bytes.size < 2) throw bad
        val end = 2 + ((bytes[0].toInt() and 0xff) shl 8) + (bytes[1].toInt() and 0xff)
        if (end > bytes.size) throw bad
        val message = try {
            json.decodeFromString(how, String(bytes, 2, end - 2, Charsets.UTF_8))
        } catch (_: SerializationException) {
            throw bad
        } catch (_: IllegalArgumentException) {
            throw bad
        }
        return message to bytes.copyOfRange(end, bytes.size)
    }

    fun openFromPc(phone: AgreeKey, pc: ByteArray, sealed: ByteArray): Pair<ToPhone, ByteArray> {
        val (message, attached) = unframe(ToPhone.serializer(), Hpke.openAuth(phone, pc, TO_PHONE, NONE, sealed))
        if (message is ToPhone.Request) message.check()
        return message to attached
    }

    fun sealToPc(phone: AgreeKey, pc: ByteArray, message: ToPc, attached: ByteArray = NONE): ByteArray =
        Hpke.sealAuth(phone, pc, TO_PC, NONE, frame(ToPc.serializer(), message, attached))

    // The PC's half, for tests.
    fun sealToPhone(pc: AgreeKey, phone: ByteArray, message: ToPhone, attached: ByteArray = NONE): ByteArray =
        Hpke.sealAuth(pc, phone, TO_PHONE, NONE, frame(ToPhone.serializer(), message, attached))

    fun openFromPhone(pc: AgreeKey, phone: ByteArray, sealed: ByteArray): Pair<ToPc, ByteArray> =
        unframe(ToPc.serializer(), Hpke.openAuth(pc, phone, TO_PC, NONE, sealed))
}
