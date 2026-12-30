package rocks.wrench.nod.protocol

import java.math.BigInteger

// BIP-340 signatures, which Nostr relays ask for on every message.
object Schnorr {
    private val P = BigInteger("fffffffffffffffffffffffffffffffffffffffffffffffffffffffefffffc2f", 16)
    private val N = BigInteger("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141", 16)
    private val G = Point(
        BigInteger("79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798", 16),
        BigInteger("483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8", 16),
        BigInteger.ONE,
    )
    private val ZERO = BigInteger.ZERO

    // Jacobian coordinates: x is X/Z^2 and y is Y/Z^3, with Z zero at infinity.
    private class Point(val x: BigInteger, val y: BigInteger, val z: BigInteger)

    private fun double(p: Point): Point {
        if (p.z.signum() == 0) return p
        val yy = (p.y * p.y).mod(P)
        val s = (p.x * yy).shiftLeft(2).mod(P)
        val m = (p.x * p.x * BigInteger.valueOf(3)).mod(P)
        val x = (m * m - s.shiftLeft(1)).mod(P)
        val y = (m * (s - x) - (yy * yy).shiftLeft(3)).mod(P)
        return Point(x, y, (p.y * p.z).shiftLeft(1).mod(P))
    }

    private fun add(p: Point, q: Point): Point {
        if (p.z.signum() == 0) return q
        if (q.z.signum() == 0) return p
        val pz = (p.z * p.z).mod(P)
        val qz = (q.z * q.z).mod(P)
        val u = (p.x * qz).mod(P)
        val s = (p.y * qz * q.z).mod(P)
        val h = (q.x * pz - u).mod(P)
        val r = (q.y * pz * p.z - s).mod(P)
        if (h.signum() == 0) return if (r.signum() == 0) double(p) else Point(BigInteger.ONE, BigInteger.ONE, ZERO)
        val hh = (h * h).mod(P)
        val hhh = (h * hh).mod(P)
        val v = (u * hh).mod(P)
        val x = (r * r - hhh - v.shiftLeft(1)).mod(P)
        return Point(x, (r * (v - x) - s * hhh).mod(P), (h * p.z * q.z).mod(P))
    }

    private fun multiply(times: BigInteger): Pair<BigInteger, BigInteger> {
        var sum = Point(BigInteger.ONE, BigInteger.ONE, ZERO)
        for (bit in times.bitLength() - 1 downTo 0) {
            sum = double(sum)
            if (times.testBit(bit)) sum = add(sum, G)
        }
        val z = sum.z.modInverse(P)
        val zz = (z * z).mod(P)
        return (sum.x * zz).mod(P) to (sum.y * zz * z).mod(P)
    }

    private fun tagged(tag: String, vararg parts: ByteArray): ByteArray {
        val name = sha256(tag.toByteArray())
        return sha256(name, name, *parts)
    }

    class Key(secret: ByteArray) {
        private val d: BigInteger

        val public: ByteArray

        init {
            val number = BigInteger(1, secret)
            if (secret.size != 32 || number.signum() == 0 || number >= N) throw Malformed("not a secp256k1 key")
            val (x, y) = multiply(number)
            public = fixed(x)
            d = if (y.testBit(0)) N - number else number
        }

        fun sign(message: ByteArray, aux: ByteArray = randomBytes(32)): ByteArray {
            val hidden = fixed(d.xor(BigInteger(1, tagged("BIP0340/aux", aux))))
            val k = BigInteger(1, tagged("BIP0340/nonce", hidden, public, message)).mod(N)
            if (k.signum() == 0) throw Malformed("try another random value")
            val (rx, ry) = multiply(k)
            val r = fixed(rx)
            val e = BigInteger(1, tagged("BIP0340/challenge", r, public, message)).mod(N)
            val even = if (ry.testBit(0)) N - k else k
            return r + fixed((even + e * d).mod(N))
        }

        companion object {
            fun generate(): Key {
                while (true) {
                    try {
                        return Key(randomBytes(32))
                    } catch (_: Malformed) {
                        continue
                    }
                }
            }
        }
    }
}
