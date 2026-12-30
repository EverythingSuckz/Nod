package rocks.wrench.nod.store

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import java.security.GeneralSecurityException
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.ProviderException
import java.security.Signature
import java.security.spec.ECGenParameterSpec
import javax.crypto.KeyAgreement
import rocks.wrench.nod.protocol.AgreeKey
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.P256

private const val STORE = "AndroidKeyStore"

private fun keystore(): KeyStore = KeyStore.getInstance(STORE).apply { load(null) }

private fun point(alias: String): ByteArray? = try {
    keystore().getCertificate(alias)?.publicKey?.let(P256::point)
} catch (_: GeneralSecurityException) {
    null
} catch (_: ProviderException) {
    null
}

private fun secretKey(alias: String): PrivateKey? = keystore().getKey(alias, null) as? PrivateKey

private fun delete(alias: String) {
    runCatching { keystore().deleteEntry(alias) }
}

private fun generate(alias: String, purpose: Int, more: KeyGenParameterSpec.Builder.() -> Unit) {
    val spec = KeyGenParameterSpec.Builder(alias, purpose)
        .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
        .apply(more)
        .build()
    KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE).run {
        initialize(spec)
        generateKeyPair()
    }
}

// Every private key is made inside the phone's secure hardware and cannot leave it.
object PhoneKeys : Keyring {
    // Signs once, straight after the owner has passed the system's check, and at no other time.
    private const val SIGN = "nod.commit"

    // Signs for a while after such a check: only for an approved batch or a late yes.
    private const val BATCH = "nod.batch"
    private const val BATCH_SECS = 30 * 60
    private const val OWNER = KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL

    private fun linkAlias(id: String) = "nod.link.$id"

    private fun make(alias: String, forSecs: Int, strongBox: Boolean) = generate(alias, KeyProperties.PURPOSE_SIGN) {
        setDigests(KeyProperties.DIGEST_SHA256)
        setUserAuthenticationRequired(true)
        setUserAuthenticationParameters(forSecs, OWNER)
        // A fingerprint added later is the owner's; it should not cost them the key.
        setInvalidatedByBiometricEnrollment(false)
        setIsStrongBoxBacked(strongBox)
    }

    private fun makeSign() = try {
        make(SIGN, 0, strongBox = true)
    } catch (_: StrongBoxUnavailableException) {
        make(SIGN, 0, strongBox = false)
    } catch (_: ProviderException) {
        make(SIGN, 0, strongBox = false)
    }

    override fun signing(): SigningKeys {
        try {
            if (begin() == Begun.Lost) {
                delete(SIGN)
                makeSign()
            }
            if (!exists(BATCH)) {
                delete(BATCH)
                make(BATCH, BATCH_SECS, strongBox = false)
            }
        } catch (_: GeneralSecurityException) {
            throw NoScreenLock()
        } catch (_: IllegalStateException) {
            throw NoScreenLock()
        } catch (_: ProviderException) {
            throw NoScreenLock()
        }
        return points() ?: throw NoScreenLock()
    }

    private fun exists(alias: String): Boolean = try {
        secretKey(alias)?.let { Signature.getInstance("SHA256withECDSA").initSign(it) } != null
    } catch (_: KeyPermanentlyInvalidatedException) {
        false
    } catch (_: GeneralSecurityException) {
        true
    }

    override fun points(): SigningKeys? {
        return SigningKeys(point(SIGN) ?: return null, point(BATCH) ?: return null)
    }

    sealed interface Begun {
        class Ready(val signature: Signature) : Begun

        data object Lost : Begun

        data object Failed : Begun
    }

    fun begin(): Begun = try {
        val key = secretKey(SIGN)
        if (key == null) Begun.Lost else Begun.Ready(Signature.getInstance("SHA256withECDSA").apply { initSign(key) })
    } catch (_: KeyPermanentlyInvalidatedException) {
        Begun.Lost
    } catch (_: GeneralSecurityException) {
        Begun.Failed
    } catch (_: ProviderException) {
        Begun.Failed
    }

    override fun signBatch(message: ByteArray): ByteArray? = try {
        secretKey(BATCH)?.let { key ->
            Signature.getInstance("SHA256withECDSA").run {
                initSign(key)
                update(message)
                P256.rawSignature(sign())
            }
        }
    } catch (_: GeneralSecurityException) {
        null
    } catch (_: ProviderException) {
        null
    }

    private class LinkKey(private val key: PrivateKey, override val public: ByteArray) : AgreeKey {
        override fun agree(with: ByteArray): ByteArray =
            KeyAgreement.getInstance("ECDH", STORE).run {
                init(key)
                doPhase(P256.publicKey(with), true)
                generateSecret()
            }
    }

    override fun newLink(id: String): AgreeKey {
        generate(linkAlias(id), KeyProperties.PURPOSE_AGREE_KEY) {}
        return checkNotNull(link(id)) { "the new key could not be read back" }
    }

    override fun link(id: String): AgreeKey? = try {
        val key = secretKey(linkAlias(id))
        val public = point(linkAlias(id))
        if (key != null && public != null) LinkKey(key, public) else null
    } catch (_: GeneralSecurityException) {
        null
    } catch (_: ProviderException) {
        null
    }

    override fun deleteLink(id: String) = delete(linkAlias(id))

    override fun wrap(secret: ByteArray) = Bytes(SecretBox.wrap(secret))

    override fun unwrap(wrapped: Bytes): ByteArray? = SecretBox.unwrap(wrapped.raw)

    fun forgetSigning() {
        delete(SIGN)
        delete(BATCH)
    }
}
