package rocks.wrench.nod.ui

import android.content.Context
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import rocks.wrench.nod.protocol.P256
import java.security.GeneralSecurityException
import java.security.Signature

object Fingerprint {
    private fun authenticators(allowScreenLock: Boolean): Int =
        if (allowScreenLock) Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL else Authenticators.BIOMETRIC_STRONG

    fun available(context: Context, allowScreenLock: Boolean): Boolean =
        BiometricManager.from(context).canAuthenticate(authenticators(allowScreenLock)) == BiometricManager.BIOMETRIC_SUCCESS

    // What may release the signing key. Without a fingerprint the screen lock is the only way.
    private fun releasers(context: Context, allowScreenLock: Boolean): Int =
        authenticators(allowScreenLock || !available(context, allowScreenLock = false))

    private fun prompt(title: String, subtitle: String?, allowed: Int): BiometricPrompt.PromptInfo =
        BiometricPrompt.PromptInfo.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setAllowedAuthenticators(allowed)
            .setConfirmationRequired(false)
            .apply { if (allowed and Authenticators.DEVICE_CREDENTIAL == 0) setNegativeButtonText("Cancel") }
            .build()

    fun confirm(
        activity: FragmentActivity,
        allowScreenLock: Boolean,
        title: String,
        subtitle: String?,
        onResult: (confirmed: Boolean) -> Unit,
    ) {
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = onResult(true)
            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = onResult(false)
        }
        BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), callback)
            .authenticate(prompt(title, subtitle, authenticators(allowScreenLock)))
    }

    fun sign(
        activity: FragmentActivity,
        allowScreenLock: Boolean,
        title: String,
        subtitle: String?,
        signature: Signature,
        message: ByteArray,
        onResult: (ByteArray?) -> Unit,
    ) {
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                val released = result.cryptoObject?.signature
                onResult(
                    try {
                        released?.run {
                            update(message)
                            P256.rawSignature(sign())
                        }
                    } catch (_: GeneralSecurityException) {
                        null
                    },
                )
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = onResult(null)
        }
        BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), callback)
            .authenticate(prompt(title, subtitle, releasers(activity, allowScreenLock)), BiometricPrompt.CryptoObject(signature))
    }
}
