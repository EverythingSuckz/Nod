package rocks.wrench.nod.protocol

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// Web Push: RFC 8291 encryption in one RFC 8188 record, and the RFC 8292 sender header.
object WebPush {
    private const val SALT_SIZE = 16
    private const val AUTH_SIZE = 16
    private const val RECORD = 4096
    private const val HEADER_SIZE = SALT_SIZE + 4 + 1 + POINT_SIZE
    private const val TOKEN_LIFE_SECS = 12 * 3600
    const val MAX_PLAIN = 4096 - HEADER_SIZE - 1 - 16

    // Who a push service can contact about misuse. The project, never the owner.
    private const val CONTACT = "https://wrench.rocks"

    private fun cipher(shared: ByteArray, auth: ByteArray, receiver: ByteArray, sender: ByteArray, salt: ByteArray): Aes {
        val info = concat("WebPush: info\u0000".toByteArray(), receiver, sender)
        val prk = hmac(salt, hkdfExpand(hmac(auth, shared), info, 32))
        return Aes(
            hkdfExpand(prk, "Content-Encoding: aes128gcm\u0000".toByteArray(), 16),
            hkdfExpand(prk, "Content-Encoding: nonce\u0000".toByteArray(), 12),
        )
    }

    fun encrypt(
        receiver: ByteArray,
        auth: ByteArray,
        plain: ByteArray,
        sender: SoftKey = SoftKey.generate(),
        salt: ByteArray = randomBytes(SALT_SIZE),
    ): ByteArray {
        if (auth.size != AUTH_SIZE) throw Malformed("the push address is malformed")
        if (plain.size > MAX_PLAIN) throw Malformed("the message is too long for a push")
        val sealed = cipher(sender.agree(receiver), auth, receiver, sender.public, salt).seal(plain + 2)
        return concat(salt, u32(RECORD), byteArrayOf(POINT_SIZE.toByte()), sender.public, sealed)
    }

    fun origin(endpoint: String): String {
        val bad = Malformed("the push address is malformed")
        val clean = endpoint.length <= 1000 && endpoint.all { it in '!'..'~' }
        val local = endpoint.startsWith("http://127.0.0.1:") || endpoint.startsWith("http://localhost:")
        if (!clean || !(endpoint.startsWith("https://") || local)) throw bad
        val start = endpoint.indexOf("://") + 3
        val end = endpoint.indexOf('/', start).takeIf { it >= 0 } ?: endpoint.length
        val host = endpoint.substring(start, end)
        if (host.isEmpty() || host.any { it in "@?#\\" }) throw bad
        return endpoint.substring(0, end)
    }

    fun senderHeader(key: SoftKey, endpoint: String, now: Long): String {
        val claims = buildJsonObject {
            put("aud", origin(endpoint))
            put("exp", now + TOKEN_LIFE_SECS)
            put("sub", CONTACT)
        }
        val head = b64("""{"typ":"JWT","alg":"ES256"}""".toByteArray())
        val text = "$head.${b64(claims.toString().toByteArray())}"
        return "vapid t=$text.${b64(key.sign(text.toByteArray()))}, k=${b64(key.public)}"
    }
}
