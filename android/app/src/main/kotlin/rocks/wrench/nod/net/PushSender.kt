package rocks.wrench.nod.net

import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import rocks.wrench.nod.Clock
import rocks.wrench.nod.protocol.Malformed
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.WebPush
import rocks.wrench.nod.seconds

// The second way back to the PC: a push through Mozilla's service, for when no relay answers.
class PushSender(http: OkHttpClient, private val clock: Clock) {
    private companion object {
        val PAUSES = longArrayOf(0, 700, 2_500)
        val BYTES = "application/octet-stream".toMediaType()
    }

    private val http = http.newBuilder().followRedirects(false).callTimeout(12, TimeUnit.SECONDS).build()

    suspend fun send(to: Push, sealed: ByteArray, ttlSecs: Long): Boolean = withContext(Dispatchers.IO) {
        for (pause in PAUSES) {
            delay(pause)
            try {
                http.newCall(request(to, sealed, ttlSecs)).execute().use {
                    if (it.isSuccessful) return@withContext true
                    if (it.code < 500 && it.code != 429) return@withContext false
                }
            } catch (_: IOException) {
                continue
            } catch (_: Malformed) {
                return@withContext false
            }
        }
        false
    }

    // A new sender key each time, so the service cannot tell that two pushes are from one phone.
    private fun request(to: Push, sealed: ByteArray, ttlSecs: Long): Request =
        Request.Builder()
            .url(to.endpoint)
            .header("Authorization", WebPush.senderHeader(SoftKey.generate(), to.endpoint, clock.seconds()))
            .header("TTL", ttlSecs.toString())
            .header("Urgency", "high")
            .header("Content-Encoding", "aes128gcm")
            .header("User-Agent", "Nod")
            .post(WebPush.encrypt(to.key.raw, to.auth.raw, sealed).toRequestBody(BYTES))
            .build()
}
