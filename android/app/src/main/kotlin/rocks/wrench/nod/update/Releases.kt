package rocks.wrench.nod.update

import java.io.IOException
import java.io.OutputStream
import java.security.MessageDigest
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request
import rocks.wrench.nod.protocol.hex

data class Release(val version: String, val file: String, val size: Long, val sha256: String)

class Refused(message: String) : IOException(message)

@Serializable
private class Latest(@SerialName("tag_name") val tag: String, val assets: List<Asset> = emptyList())

@Serializable
private class Asset(val name: String, val size: Long, val digest: String? = null)

// New versions are the releases on GitHub. The file has to be the one GitHub names there.
class Releases(private val http: OkHttpClient, private val api: String, private val site: String) {
    companion object {
        private const val LARGEST = 200L * 1024 * 1024
        private val files = mapOf("arm64-v8a" to "Nod-android-arm64.apk", "armeabi-v7a" to "Nod-android-armv7.apk")
        private val json = Json { ignoreUnknownKeys = true }

        fun of(http: OkHttpClient, repository: String) =
            Releases(http, repository.replace("https://github.com/", "https://api.github.com/repos/"), repository)

        private fun number(version: String): Int? {
            val parts = version.split(".").map { it.toIntOrNull()?.takeIf { part -> part in 0..99 } ?: return null }
            return if (parts.size == 3) parts.fold(0) { all, part -> all * 100 + part } else null
        }

        fun newer(answer: String, than: String, processors: List<String>): Release? {
            val latest = json.decodeFromString<Latest>(answer)
            val version = latest.tag.removePrefix("v")
            if ((number(version) ?: return null) <= (number(than) ?: return null)) return null
            val asset = processors.firstNotNullOfOrNull { kind -> latest.assets.find { it.name == files[kind] } } ?: return null
            val sha256 = asset.digest?.takeIf { it.startsWith("sha256:") }?.removePrefix("sha256:")?.lowercase() ?: return null
            return Release(version, asset.name, asset.size, sha256).takeIf { asset.size in 1..LARGEST }
        }
    }

    fun newer(than: String, processors: List<String>): Release? {
        val request = Request.Builder().url("$api/releases/latest").header("Accept", "application/vnd.github+json")
        http.newCall(request.build()).execute().use { answer ->
            if (answer.code == 404) return null
            if (!answer.isSuccessful) throw Refused("GitHub answered ${answer.code}.")
            return newer(answer.body!!.string(), than, processors)
        }
    }

    fun fetch(release: Release, to: OutputStream, percent: (Int) -> Unit) {
        val request = Request.Builder().url("$site/releases/download/v${release.version}/${release.file}")
        http.newCall(request.build()).execute().use { answer ->
            if (!answer.isSuccessful) throw Refused("GitHub answered ${answer.code}.")
            val from = answer.body!!.byteStream()
            val hash = MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(64 * 1024)
            var done = 0L
            while (done <= release.size) {
                val count = from.read(buffer)
                if (count < 0) break
                to.write(buffer, 0, count)
                hash.update(buffer, 0, count)
                done += count
                percent((done * 100 / release.size).toInt().coerceAtMost(100))
            }
            if (done != release.size || hex(hash.digest()) != release.sha256) throw Refused("The download is not the file GitHub names.")
        }
    }
}
