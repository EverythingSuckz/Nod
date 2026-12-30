package rocks.wrench.nod.protocol

import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

class Malformed(message: String) : Exception(message)

fun b64(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

fun unb64(text: String): ByteArray {
    if ('=' in text) throw Malformed("not base64url")
    return try {
        Base64.getUrlDecoder().decode(text)
    } catch (_: IllegalArgumentException) {
        throw Malformed("not base64url")
    }
}

fun unb64(text: String, size: Int): ByteArray =
    unb64(text).also { if (it.size != size) throw Malformed("wrong length") }

fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it) }

private val random = SecureRandom()

fun randomBytes(size: Int): ByteArray = ByteArray(size).also(random::nextBytes)

fun sha256(vararg parts: ByteArray): ByteArray = digest("SHA-256", parts)

fun sha512(vararg parts: ByteArray): ByteArray = digest("SHA-512", parts)

fun sha1(vararg parts: ByteArray): ByteArray = digest("SHA-1", parts)

private fun digest(name: String, parts: Array<out ByteArray>): ByteArray =
    MessageDigest.getInstance(name).run {
        parts.forEach(::update)
        digest()
    }

fun u32(value: Int): ByteArray =
    byteArrayOf((value ushr 24).toByte(), (value ushr 16).toByte(), (value ushr 8).toByte(), value.toByte())

fun concat(vararg parts: ByteArray): ByteArray {
    val out = ByteArray(parts.sumOf { it.size })
    var at = 0
    for (part in parts) {
        part.copyInto(out, at)
        at += part.size
    }
    return out
}

@Serializable(with = BytesSerializer::class)
class Bytes(val raw: ByteArray) {
    val text: String by lazy { b64(raw) }

    override fun equals(other: Any?) = other is Bytes && raw.contentEquals(other.raw)

    override fun hashCode() = raw.contentHashCode()

    override fun toString() = text
}

object BytesSerializer : KSerializer<Bytes> {
    override val descriptor = PrimitiveSerialDescriptor("Bytes", PrimitiveKind.STRING)

    override fun serialize(encoder: Encoder, value: Bytes) = encoder.encodeString(value.text)

    override fun deserialize(decoder: Decoder): Bytes = Bytes(unb64(decoder.decodeString()))
}
