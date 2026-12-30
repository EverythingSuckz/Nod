package rocks.wrench.nod.store

import rocks.wrench.nod.protocol.AgreeKey
import rocks.wrench.nod.protocol.Bytes

class NoScreenLock : Exception()

class SigningKeys(val sign: ByteArray, val batch: ByteArray)

// The phone's keys, apart from Android so that everything using them can be tested without it.
interface Keyring {
    fun signing(): SigningKeys

    fun points(): SigningKeys?

    fun signBatch(message: ByteArray): ByteArray?

    fun newLink(id: String): AgreeKey

    fun link(id: String): AgreeKey?

    fun deleteLink(id: String)

    fun wrap(secret: ByteArray): Bytes

    fun unwrap(wrapped: Bytes): ByteArray?
}
