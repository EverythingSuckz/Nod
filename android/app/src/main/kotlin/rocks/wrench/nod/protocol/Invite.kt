package rocks.wrench.nod.protocol

import java.math.BigInteger
import kotlinx.serialization.Serializable

@Serializable
data class Hello(
    val name: String,
    val key: String,
    val sign: String,
    val batch: String,
    val push: Push,
    val mailbox: String,
)

private const val NAME_MAX = 60

fun shortName(text: String): String {
    val clean = visible(text.filterNot { it.isISOControl() }.tidy())
    return clean.substring(0, clean.offsetByCodePoints(0, clean.codePointCount(0, clean.length).coerceAtMost(NAME_MAX)))
}

class Invite(
    val key: ByteArray,
    val secret: ByteArray,
    val sender: ByteArray,
    val relays: List<String>,
    val pc: String,
) {
    val meeting: ByteArray get() = sha256("nod/2 meet".toByteArray(), secret)

    // Sealed so that a photo of the code does not reveal the phone's keys.
    fun answer(hello: Hello): ByteArray =
        Hpke.sealPsk(key, secret, LINK, LINK, ByteArray(0), Messages.frame(Hello.serializer(), hello))

    fun code(hello: Hello): String {
        val parts = listOf(hello.key, hello.sign, hello.batch, hello.mailbox)
            .map { it.toByteArray() }
            .flatMap { listOf(u32(it.size), it) }
        val digest = sha256("nod/2 code".toByteArray(), key, secret, *parts.toTypedArray())
        return "%06d".format(BigInteger(1, digest.copyOf(8)).mod(BigInteger.valueOf(1_000_000)).toInt())
    }

    companion object {
        private const val PREFIX = "nod://link?"
        private val LINK = "nod/2 link".toByteArray()

        private fun unpercent(text: String): String {
            val bad = Malformed("the code is malformed")
            val out = mutableListOf<Byte>()
            var at = 0
            while (at < text.length) {
                if (text[at] != '%') {
                    if (text[at].code > 127) throw bad
                    out += text[at++].code.toByte()
                    continue
                }
                val digits = (1..2).map { Character.digit(text.getOrNull(at + it) ?: throw bad, 16) }
                if (digits.any { it < 0 }) throw bad
                out += (digits[0] * 16 + digits[1]).toByte()
                at += 3
            }
            return String(out.toByteArray(), Charsets.UTF_8).also { if ('\uFFFD' in it) throw bad }
        }

        fun parse(text: String): Invite {
            val bad = Malformed("the code is malformed")
            if (!text.startsWith(PREFIX)) throw Malformed("this is not a Nod code")
            val fields = mutableMapOf<String, String>()
            for (pair in text.removePrefix(PREFIX).split('&')) {
                val equals = pair.indexOf('=')
                if (equals < 0 || fields.put(pair.substring(0, equals), pair.substring(equals + 1)) != null) throw bad
            }
            fun field(name: String) = fields[name] ?: throw bad
            if (field("v") != "2") throw Malformed("this code needs another version of Nod")
            val relays = field("r").split(',').map { Nostr.relayAddress(unpercent(it)) }
            if (relays.size > Nostr.MAX_RELAYS) throw bad
            return Invite(
                key = unb64(field("k"), POINT_SIZE).also(P256::publicKey),
                secret = unb64(field("s"), 32),
                sender = unb64(field("u"), POINT_SIZE).also(P256::publicKey),
                relays = relays,
                pc = shortName(unpercent(field("n"))),
            )
        }
    }
}
