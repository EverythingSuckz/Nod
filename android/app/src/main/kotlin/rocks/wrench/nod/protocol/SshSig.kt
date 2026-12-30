package rocks.wrench.nod.protocol

import java.util.Base64

// The signature format of ssh-keygen -Y, for the one kind of key a phone has.
object SshSig {
    private const val ECDSA = "ecdsa-sha2-nistp256"
    private const val NAMESPACE = "git"
    private const val HASH = "sha512"
    private const val LINE = 70
    private val MAGIC = "SSHSIG".toByteArray()

    private fun put(bytes: ByteArray) = u32(bytes.size) + bytes

    private fun put(text: String) = put(text.toByteArray())

    private fun putNumber(bytes: ByteArray): ByteArray {
        val short = bytes.dropWhile { it == 0.toByte() }.toByteArray()
        return put(if (short.isNotEmpty() && short[0] < 0) byteArrayOf(0) + short else short)
    }

    // It names git, so the signature is good for nothing else.
    fun toSign(message: ByteArray): ByteArray = concat(MAGIC, put(NAMESPACE), put(""), put(HASH), put(sha512(message)))

    fun blob(point: ByteArray): ByteArray = concat(put(ECDSA), put("nistp256"), put(point))

    fun line(point: ByteArray): String = "$ECDSA ${Base64.getEncoder().encodeToString(blob(point))}"

    fun fingerprint(point: ByteArray): String =
        "SHA256:" + Base64.getEncoder().withoutPadding().encodeToString(sha256(blob(point)))

    // `raw` is r then s, 32 bytes each. The result is what git stores in the commit.
    fun armored(point: ByteArray, raw: ByteArray): String {
        if (raw.size != 64) throw Malformed("the signature is malformed")
        val pair = putNumber(raw.copyOfRange(0, 32)) + putNumber(raw.copyOfRange(32, 64))
        val envelope = concat(
            MAGIC,
            u32(1),
            put(blob(point)),
            put(NAMESPACE),
            put(""),
            put(HASH),
            put(put(ECDSA) + put(pair)),
        )
        val lines = Base64.getEncoder().encodeToString(envelope).chunked(LINE)
        return (listOf("-----BEGIN SSH SIGNATURE-----") + lines + "-----END SSH SIGNATURE-----").joinToString("") { "$it\n" }
    }
}
