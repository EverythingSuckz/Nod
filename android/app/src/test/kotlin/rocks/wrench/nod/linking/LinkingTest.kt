package rocks.wrench.nod.linking

import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import rocks.wrench.nod.FakePush
import rocks.wrench.nod.FakeRelay
import rocks.wrench.nod.FastClock
import rocks.wrench.nod.SoftKeyring
import rocks.wrench.nod.net.Lines
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Hello
import rocks.wrench.nod.protocol.Hpke
import rocks.wrench.nod.protocol.Invite
import rocks.wrench.nod.protocol.Messages
import rocks.wrench.nod.protocol.Push
import rocks.wrench.nod.protocol.SoftKey
import rocks.wrench.nod.protocol.ToPc
import rocks.wrench.nod.protocol.b64
import rocks.wrench.nod.protocol.randomBytes
import rocks.wrench.nod.requests.Inbox
import rocks.wrench.nod.store.LinkStore
import rocks.wrench.nod.until

class LinkingTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val http = OkHttpClient()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val relay = FakeRelay()
    private val service = FakePush()
    private val clock = FastClock()
    private val keys = SoftKeyring()
    private val links by lazy { LinkStore(File(folder.root, "links.json")) }
    private val lines = Lines(http, clock, scope) { _, _ -> }
    private val pcKey = SoftKey.generate()
    private val pcSender = SoftKey.generate()
    private val secret = randomBytes(32)

    private val registered = CopyOnWriteArrayList<String>()
    private var refuse: LinkFailure? = null
    private val addresses = object : PushAddresses {
        override suspend fun register(id: String, pc: String, sender: ByteArray): Push {
            refuse?.let { throw LinkFailed(it) }
            assertTrue(sender.contentEquals(pcSender.public))
            registered += id
            return service.address
        }

        override fun unregister(id: String) {
            registered -= id
        }
    }
    private val keeper by lazy { Keeper(clock, scope, links, Inbox(clock), keys, addresses, lines) {} }
    private val linking by lazy { Linking(clock, links, keys, addresses, lines, keeper, "Nothing Phone (2)") }

    @After
    fun stop() {
        scope.cancel()
        relay.close()
        service.close()
        http.dispatcher.executorService.shutdown()
        http.connectionPool.evictAll()
    }

    private fun code(address: String = relay.url) =
        "nod://link?v=2&k=${b64(pcKey.public)}&s=${b64(secret)}&u=${b64(pcSender.public)}&r=${address.replace(":", "%3A").replace("/", "%2F")}&n=DESKTOP"

    private fun hello(): Hello {
        val link = "nod/2 link".toByteArray()
        val opened = Hpke.openPsk(pcKey, secret, link, link, ByteArray(0), relay.events.first().body())
        return Messages.unframe(Hello.serializer(), opened).first
    }

    private fun failure(): LinkFailure? = (linking.state.value as? LinkState.Failed)?.reason

    @Test
    fun a_scan_links_once_the_pc_says_yes() {
        val run = scope.launch { linking.run(code()) }
        until("a number") { linking.state.value is LinkState.Comparing }
        val hello = hello()
        val shown = linking.state.value as LinkState.Comparing
        assertEquals(Invite.parse(code()).code(hello), shown.code)
        assertEquals("DESKTOP", shown.pc)
        assertEquals("Nothing Phone (2)", hello.name)
        assertEquals(b64(keys.sign.public), hello.sign)
        assertEquals(b64(keys.batch.public), hello.batch)
        assertEquals(service.address, hello.push)
        val link = links.links.value.single()
        assertEquals(false, link.confirmed)
        links.change(link.id) { it.copy(confirmed = true) }
        until("the end") { run.isCompleted }
        assertEquals(LinkState.Linked("DESKTOP"), linking.state.value)
        assertEquals(listOf(link.id), registered)
    }

    @Test
    fun leaving_before_the_pc_answers_keeps_nothing() {
        val run = scope.launch { linking.run(code()) }
        until("a number") { linking.state.value is LinkState.Comparing }
        val id = links.links.value.single().id
        run.cancel()
        until("the link to go") { links.links.value.isEmpty() && registered.isEmpty() }
        until("the key to go") { keys.link(id) == null }
    }

    @Test
    fun each_failure_has_its_own_reason_and_keeps_nothing() = runBlocking<Unit> {
        linking.run("https://example.com")
        assertEquals(LinkFailure.NOT_NOD, failure())
        linking.run("nod://pair?v=1&id=x")
        assertEquals(LinkFailure.OTHER_VERSION, failure())
        linking.run(code().replace("v=2", "v=3"))
        assertEquals(LinkFailure.OTHER_VERSION, failure())
        refuse = LinkFailure.NO_PUSH_SERVICE
        linking.run(code())
        assertEquals(LinkFailure.NO_PUSH_SERVICE, failure())
        refuse = null
        keys.hasScreenLock = false
        linking.run(code())
        assertEquals(LinkFailure.NO_SCREEN_LOCK, failure())
        assertTrue(links.links.value.isEmpty())
        assertTrue(registered.isEmpty())
    }

    private fun linkUp(): String {
        val run = scope.launch { linking.run(code()) }
        until("a number") { linking.state.value is LinkState.Comparing }
        val id = links.links.value.single().id
        links.change(id) { it.copy(confirmed = true) }
        until("the end") { run.isCompleted }
        return id
    }

    private fun card(phone: ByteArray): ToPc = Messages.openFromPhone(pcKey, phone, relay.kept.last().body()).first

    @Test
    fun a_new_push_address_is_left_where_the_pc_looks() {
        val id = linkUp()
        val phone = keys.link(id)!!.public
        val mailbox = hello().mailbox
        keeper.onAddress(id, service.address)
        val moved = Push("https://push.example/new", Bytes(SoftKey.generate().public), Bytes(randomBytes(16)))
        keeper.onAddress(id, moved)
        until("the card") { links.get(id)?.cardDue == false && relay.kept.isNotEmpty() }
        assertEquals("the same address is no news", 1, relay.kept.size)
        assertEquals(mailbox, relay.kept.single().pubkey)
        assertEquals(moved, (card(phone) as ToPc.Card).push)
        assertEquals(moved, links.get(id)?.push)
    }

    @Test
    fun unlinking_forgets_the_pc_and_leaves_word() {
        val id = linkUp()
        val phone = keys.link(id)!!.public
        assertNotNull(links.get(id))
        keeper.unlink(id)
        assertNull(links.get(id))
        assertTrue(registered.isEmpty())
        until("word for the PC") { relay.kept.isNotEmpty() }
        assertTrue(card(phone) is ToPc.Unlinked)
        until("the key to go") { keys.link(id) == null }
    }

    @Test
    fun a_link_left_half_made_is_cleared_away() {
        val run = scope.launch { linking.run(code()) }
        until("a number") { linking.state.value is LinkState.Comparing }
        keeper.dropUnfinished()
        assertEquals("one being made is left alone", 1, links.links.value.size)
        clock.skip(11 * 60_000)
        keeper.dropUnfinished()
        assertTrue(links.links.value.isEmpty())
        run.cancel()
    }
}
