package rocks.wrench.nod.store

import java.io.File
import java.io.IOException
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json

private val json = Json { ignoreUnknownKeys = true }

internal fun <T> File.readAs(how: KSerializer<T>): T? =
    try {
        if (isFile) json.decodeFromString(how, readText()) else null
    } catch (_: IOException) {
        null
    } catch (_: IllegalArgumentException) {
        null
    }

@Throws(IOException::class)
internal fun <T> File.writeAs(how: KSerializer<T>, value: T) {
    parentFile?.mkdirs()
    val temp = File("$path.tmp")
    temp.writeText(json.encodeToString(how, value))
    if (!temp.renameTo(this)) {
        delete()
        if (!temp.renameTo(this)) throw IOException("could not replace $name")
    }
}
