package rocks.wrench.nod.protocol

import java.security.GeneralSecurityException
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

internal fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray =
    Mac.getInstance("HmacSHA256").run {
        init(SecretKeySpec(key.takeIf { it.isNotEmpty() } ?: ByteArray(32), "HmacSHA256"))
        parts.forEach(::update)
        doFinal()
    }

// The first `size` bytes of HKDF-Expand. No use here needs more than one block.
internal fun hkdfExpand(prk: ByteArray, info: ByteArray, size: Int): ByteArray =
    hmac(prk, info, byteArrayOf(1)).copyOf(size)

internal class Aes(private val key: ByteArray, private val nonce: ByteArray) {
    fun seal(plain: ByteArray, aad: ByteArray = ByteArray(0)): ByteArray = run(Cipher.ENCRYPT_MODE, plain, aad)

    fun open(sealed: ByteArray, aad: ByteArray = ByteArray(0)): ByteArray =
        try {
            run(Cipher.DECRYPT_MODE, sealed, aad)
        } catch (_: GeneralSecurityException) {
            throw Malformed("did not open")
        }

    private fun run(mode: Int, bytes: ByteArray, aad: ByteArray): ByteArray =
        Cipher.getInstance("AES/GCM/NoPadding").run {
            init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
            updateAAD(aad)
            doFinal(bytes)
        }
}

// RFC 9180: DHKEM(P-256, HKDF-SHA256), HKDF-SHA256, AES-128-GCM, one message per context.
object Hpke {
    private const val MODE_PSK = 1
    private const val MODE_AUTH = 2
    private val EMPTY = ByteArray(0)
    private val VERSION = "HPKE-v1".toByteArray()
    private val KEM = concat("KEM".toByteArray(), byteArrayOf(0, 0x10))
    private val SUITE = concat("HPKE".toByteArray(), byteArrayOf(0, 0x10, 0, 1, 0, 1))

    private fun extract(suite: ByteArray, salt: ByteArray, label: String, ikm: ByteArray) =
        hmac(salt, VERSION, suite, label.toByteArray(), ikm)

    private fun expand(prk: ByteArray, suite: ByteArray, label: String, info: ByteArray, size: Int) =
        hkdfExpand(prk, concat(byteArrayOf(0, size.toByte()), VERSION, suite, label.toByteArray(), info), size)

    private fun kem(dh: ByteArray, context: ByteArray) =
        expand(extract(KEM, EMPTY, "eae_prk", dh), KEM, "shared_secret", context, 32)

    private fun schedule(mode: Int, shared: ByteArray, info: ByteArray, psk: ByteArray, pskId: ByteArray): Aes {
        val context = concat(
            byteArrayOf(mode.toByte()),
            extract(SUITE, EMPTY, "psk_id_hash", pskId),
            extract(SUITE, EMPTY, "info_hash", info),
        )
        val secret = extract(SUITE, shared, "secret", psk)
        return Aes(expand(secret, SUITE, "key", context, 16), expand(secret, SUITE, "base_nonce", context, 12))
    }

    private fun split(sealed: ByteArray): Pair<ByteArray, ByteArray> {
        if (sealed.size < POINT_SIZE) throw Malformed("did not open")
        return sealed.copyOf(POINT_SIZE) to sealed.copyOfRange(POINT_SIZE, sealed.size)
    }

    fun sealPsk(
        to: ByteArray,
        psk: ByteArray,
        pskId: ByteArray,
        info: ByteArray,
        aad: ByteArray,
        plain: ByteArray,
        once: SoftKey = SoftKey.generate(),
    ): ByteArray {
        val shared = kem(once.agree(to), concat(once.public, to))
        return once.public + schedule(MODE_PSK, shared, info, psk, pskId).seal(plain, aad)
    }

    fun openPsk(me: AgreeKey, psk: ByteArray, pskId: ByteArray, info: ByteArray, aad: ByteArray, sealed: ByteArray): ByteArray {
        val (enc, body) = split(sealed)
        val shared = kem(me.agree(enc), concat(enc, me.public))
        return schedule(MODE_PSK, shared, info, psk, pskId).open(body, aad)
    }

    fun sealAuth(
        from: AgreeKey,
        to: ByteArray,
        info: ByteArray,
        aad: ByteArray,
        plain: ByteArray,
        once: SoftKey = SoftKey.generate(),
    ): ByteArray {
        val shared = kem(concat(once.agree(to), from.agree(to)), concat(once.public, to, from.public))
        return once.public + schedule(MODE_AUTH, shared, info, EMPTY, EMPTY).seal(plain, aad)
    }

    fun openAuth(me: AgreeKey, from: ByteArray, info: ByteArray, aad: ByteArray, sealed: ByteArray): ByteArray {
        val (enc, body) = split(sealed)
        val shared = kem(concat(me.agree(enc), me.agree(from)), concat(enc, me.public, from))
        return schedule(MODE_AUTH, shared, info, EMPTY, EMPTY).open(body, aad)
    }
}
