package rocks.wrench.nod.store

import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Push

@Serializable
data class Link(
    val id: String,
    val pc: String,
    val key: Bytes,
    // The only sender whose pushes reach this link.
    val sender: Bytes,
    val relays: List<String>,
    val linkedAt: Long,
    val mailbox: Bytes,
    val push: Push,
    val confirmed: Boolean = false,
    val cardDue: Boolean = false,
)

class LinkStore(private val file: File) {
    private val how = ListSerializer(Link.serializer())
    private val all = MutableStateFlow(file.readAs(how).orEmpty())
    val links: StateFlow<List<Link>> = all

    fun get(id: String): Link? = all.value.firstOrNull { it.id == id }

    @Synchronized
    private fun save(links: List<Link>) {
        if (links == all.value) return
        file.writeAs(how, links)
        all.value = links
    }

    @Synchronized
    fun put(link: Link) = save(all.value.filterNot { it.id == link.id } + link)

    @Synchronized
    fun change(id: String, change: (Link) -> Link) = save(all.value.map { if (it.id == id) change(it) else it })

    @Synchronized
    fun remove(id: String) = save(all.value.filterNot { it.id == id })
}
