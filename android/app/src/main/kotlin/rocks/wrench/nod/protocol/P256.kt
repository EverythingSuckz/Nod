package rocks.wrench.nod.protocol

import java.math.BigInteger
import java.security.AlgorithmParameters
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.PrivateKey
import java.security.PublicKey
import java.security.Signature
import java.security.interfaces.ECPrivateKey
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPrivateKeySpec
import java.security.spec.ECPublicKeySpec
import javax.crypto.KeyAgreement

const val POINT_SIZE = 65

interface AgreeKey {
    val public: ByteArray

    fun agree(with: ByteArray): ByteArray
}

object P256 {
    private val curve: ECParameterSpec by lazy {
        AlgorithmParameters.getInstance("EC").run {
            init(ECGenParameterSpec("secp256r1"))
            getParameterSpec(ECParameterSpec::class.java)
        }
    }
    private val prime = BigInteger("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff", 16)

    fun point(key: PublicKey): ByteArray {
        val at = (key as ECPublicKey).w
        return concat(byteArrayOf(4), fixed(at.affineX), fixed(at.affineY))
    }

    fun publicKey(point: ByteArray): PublicKey {
        val bad = Malformed("not a P-256 public key")
        if (point.size != POINT_SIZE || point[0] != 4.toByte()) throw bad
        val x = BigInteger(1, point.copyOfRange(1, 33))
        val y = BigInteger(1, point.copyOfRange(33, 65))
        val right = (x.pow(3) + curve.curve.a * x + curve.curve.b).mod(prime)
        if (x >= prime || y >= prime || (y * y).mod(prime) != right) throw bad
        return KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(ECPoint(x, y), curve))
    }

    fun privateKey(secret: ByteArray): PrivateKey =
        KeyFactory.getInstance("EC").generatePrivate(ECPrivateKeySpec(BigInteger(1, secret), curve))

    fun verify(point: ByteArray, message: ByteArray, raw: ByteArray): Boolean =
        Signature.getInstance("SHA256withECDSA").run {
            initVerify(publicKey(point))
            update(message)
            verify(derSignature(raw))
        }

    // From the form Java and the Keystore use to r then s, 32 bytes each, and back.
    fun rawSignature(der: ByteArray): ByteArray {
        val bad = Malformed("the signature is malformed")
        var at = 0
        fun next(): Int = der.getOrNull(at++)?.toInt()?.and(0xff) ?: throw bad
        fun number(): ByteArray {
            if (next() != 2) throw bad
            val size = next()
            if (size > 33 || at + size > der.size) throw bad
            return fixed(BigInteger(1, der.copyOfRange(at, at + size))).also { at += size }
        }
        if (next() != 0x30 || next() != der.size - 2) throw bad
        val pair = concat(number(), number())
        if (at != der.size) throw bad
        return pair
    }

    private fun derSignature(raw: ByteArray): ByteArray {
        if (raw.size != 64) throw Malformed("the signature is malformed")
        val pair = listOf(raw.copyOfRange(0, 32), raw.copyOfRange(32, 64)).map {
            val number = BigInteger(1, it).toByteArray()
            concat(byteArrayOf(2, number.size.toByte()), number)
        }
        return concat(byteArrayOf(0x30, pair.sumOf { it.size }.toByte()), pair[0], pair[1])
    }
}

fun fixed(number: BigInteger): ByteArray {
    val bytes = number.toByteArray()
    val zeros = bytes.takeWhile { it == 0.toByte() }.size.coerceAtMost(bytes.size - 1)
    val short = bytes.copyOfRange(zeros, bytes.size)
    if (short.size > 32) throw Malformed("the number is too large")
    return ByteArray(32 - short.size) + short
}

class SoftKey private constructor(private val private: PrivateKey, override val public: ByteArray) : AgreeKey {
    companion object {
        fun generate(): SoftKey {
            val pair = KeyPairGenerator.getInstance("EC").run {
                initialize(ECGenParameterSpec("secp256r1"))
                generateKeyPair()
            }
            return SoftKey(pair.private, P256.point(pair.public))
        }

        fun of(secret: ByteArray, public: ByteArray): SoftKey {
            P256.publicKey(public)
            return SoftKey(P256.privateKey(secret), public)
        }
    }

    val secret: ByteArray get() = fixed((private as ECPrivateKey).s)

    override fun agree(with: ByteArray): ByteArray =
        KeyAgreement.getInstance("ECDH").run {
            init(private)
            doPhase(P256.publicKey(with), true)
            generateSecret()
        }

    fun sign(message: ByteArray): ByteArray =
        P256.rawSignature(
            Signature.getInstance("SHA256withECDSA").run {
                initSign(private)
                update(message)
                sign()
            },
        )
}
