package rocks.wrench.nod.protocol

import java.io.File
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.add
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

// The same bytes the PC's code is checked against.
class VectorsTest {
    private val vectors = Messages.json
        .parseToJsonElement(File(System.getProperty("nod.vectors") ?: "../../protocol/vectors.json").readText())
        .jsonObject

    private fun list(name: String) = vectors.getValue(name).jsonArray

    private fun JsonElement.text(name: String) = jsonObject.getValue(name).jsonPrimitive.contentOrNull

    private fun JsonElement.bytes(name: String) = unb64(text(name)!!)

    private fun JsonElement.hex(name: String) = unhex(text(name).orEmpty())

    private fun JsonElement.strings(name: String) = jsonObject.getValue(name).jsonArray.map { it.jsonPrimitive.content }

    private fun unhex(text: String) = text.chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    @Test
    fun hpkeMatchesTheStandard() {
        assertEquals(2, list("hpke").size)
        for (v in list("hpke")) {
            val info = v.hex("info")
            val aad = v.hex("aad")
            val plain = v.hex("pt")
            val whole = v.hex("enc") + v.hex("ct")
            val me = SoftKey.of(v.hex("skRm"), v.hex("pkRm"))
            val once = SoftKey.of(v.hex("skEm"), v.hex("pkEm"))
            if (v.jsonObject.getValue("mode").jsonPrimitive.int == 1) {
                val (psk, id) = v.hex("psk") to v.hex("psk_id")
                assertArrayEquals(plain, Hpke.openPsk(me, psk, id, info, aad, whole))
                assertArrayEquals(whole, Hpke.sealPsk(me.public, psk, id, info, aad, plain, once))
            } else {
                val from = SoftKey.of(v.hex("skSm"), v.hex("pkSm"))
                assertArrayEquals(plain, Hpke.openAuth(me, from.public, info, aad, whole))
                assertArrayEquals(whole, Hpke.sealAuth(from, me.public, info, aad, plain, once))
                val stranger = SoftKey.generate().public
                assertThrows(Malformed::class.java) { Hpke.openAuth(me, stranger, info, aad, whole) }
            }
        }
    }

    @Test
    fun relaySignaturesMatchTheStandard() {
        assertEquals(4, list("bip340").size)
        for (v in list("bip340")) {
            val key = Schnorr.Key(v.hex("secret"))
            assertEquals(v.text("public")!!.lowercase(), hex(key.public))
            assertEquals(v.text("signature")!!.lowercase(), hex(key.sign(v.hex("message"), v.hex("aux"))))
        }
    }

    @Test
    fun commitsAreReadAsThePcReadsThem() {
        for (v in list("objects")) {
            val commit = GitObject.parse(v.bytes("raw"))
            fun person(name: String) = v.strings(name).let { Person(it[0], it[1], it[2].toLong(), it[3]) }
            assertEquals(v.text("kind"), commit.kind.title)
            assertEquals(v.text("target"), commit.target)
            assertEquals(v.strings("parents"), commit.parents)
            assertEquals(person("author"), commit.author)
            assertEquals(person("committer"), commit.committer)
            assertEquals(v.text("tag"), commit.tag)
            assertEquals(v.strings("extra"), commit.extra)
            assertEquals(v.text("message"), commit.message)
            assertEquals(v.text("subject"), commit.subject)
            assertEquals(v.text("content_key"), commit.contentKey)
            assertEquals(v.text("signed_id"), commit.signedId(v.text("armored")!!))
        }
        for (raw in list("refused")) {
            assertThrows(Malformed::class.java) { GitObject.parse(unb64(raw.jsonPrimitive.content)) }
        }
    }

    @Test
    fun hiddenCharactersAreWrittenOutTheSameWay() {
        for (v in list("visible")) assertEquals(v.text("out"), visible(v.text("in")!!))
    }

    @Test
    fun signaturesAreWrittenAsSshWritesThem() {
        val v = vectors.getValue("sshsig")
        val point = v.bytes("public")
        assertEquals(v.text("line"), SshSig.line(point))
        assertEquals(v.text("fingerprint"), SshSig.fingerprint(point))
        assertArrayEquals(v.bytes("to_sign"), SshSig.toSign(v.bytes("message")))
        for (one in v.jsonObject.getValue("signatures").jsonArray) {
            assertEquals(one.text("armored"), SshSig.armored(point, one.bytes("raw")))
        }
    }

    @Test
    fun messagesAreWrittenAsThePcWritesThem() {
        val v = vectors.getValue("frames")
        fun <T> check(name: String, how: kotlinx.serialization.KSerializer<T>): List<T> =
            v.strings(name).map(::unb64).map { bytes ->
                val (message, attached) = Messages.unframe(how, bytes)
                val again = Messages.frame(how, message, attached)
                assertEquals(String(bytes), String(again))
                message
            }
        val toPhone = check("to_phone", ToPhone.serializer())
        assertEquals(10, toPhone.size)
        val request = toPhone[1] as ToPhone.Request
        assertEquals("claude.exe", request.by)
        assertEquals(listOf(4L, 120L, 7L), request.changed)
        val files = listOf(FileChange("src/a.rs", 12, 0), FileChange("naïve \"quoted\".txt", 108, 7))
        assertEquals(files, request.changes)
        assertTrue(request.isCut)
        assertEquals(listOf(emptyList(), files), toPhone.filterIsInstance<ToPhone.Whole>().map { it.changes })
        assertEquals(Offer(BatchKind.REBASE, 2, 9), request.offer)
        assertTrue(request.bare && request.test && !request.big)
        assertEquals(Flagged("config/.env", 2), request.secret)
        assertEquals(Flagged(".github/workflows/release.yml", 1), request.workflow)
        val answers = check("to_pc", ToPc.serializer()).filterIsInstance<ToPc.Answer>()
        assertEquals(listOf(null, null, null, "Split it"), answers.map { it.why })
    }

    @Test
    fun theLinkCodeIsReadTheSameWay() {
        val v = vectors.getValue("link")
        val invite = Invite.parse(v.text("text")!!)
        assertArrayEquals(v.bytes("key"), invite.key)
        assertArrayEquals(v.bytes("secret"), invite.secret)
        assertArrayEquals(v.bytes("sender"), invite.sender)
        assertEquals(v.strings("relays"), invite.relays)
        assertEquals(v.text("pc"), invite.pc)
        assertEquals(v.text("meeting"), hex(invite.meeting))
        val hello = Messages.json.decodeFromJsonElement(Hello.serializer(), v.jsonObject.getValue("hello"))
        assertEquals(v.text("code"), invite.code(hello))
    }

    @Test
    fun malformedLinkCodesAreRefused() {
        val good = vectors.getValue("link").text("text")!!
        val bad = listOf(
            "https://example.com",
            good.replace("v=2", "v=3"),
            good.replace("&n=", "&k=1&n="),
            good.replace(Regex("&s=[^&]*"), ""),
            good.replace(Regex("&s=[^&]*"), "&s=AAAA"),
            good.replace("nos.lol", "nos.lol%zz"),
            good.replace("nos.lol", List(9) { "a.b" }.joinToString(",")),
        )
        for (text in bad) assertThrows(text, Malformed::class.java) { Invite.parse(text) }
    }

    @Test
    fun relayWordsMatch() {
        val v = vectors.getValue("relays")
        fun json(text: String) = Messages.json.parseToJsonElement(text)
        val published = json(v.text("publish")!!)
        val said = published.jsonArray
        val event = (Nostr.hear("""["EVENT","in",${said[1]}]""") as Nostr.Heard.Got).event
        assertEquals(published, json(Nostr.publish(event)))
        assertEquals(json(v.text("listen")!!), json(Nostr.listen("in", ByteArray(32) { 0x22 })))
        assertTrue(event.isFor(ByteArray(32) { 0x22 }))
        for (one in v.jsonObject.getValue("addresses").jsonArray) {
            val made = runCatching { Nostr.relayAddress(one.text("in")!!) }.getOrNull()
            assertEquals(one.text("in"), one.text("out"), made)
        }
    }

    @Test
    fun batchesFollowTheSameRule() {
        for (v in list("chains")) {
            val offer = Messages.json.decodeFromJsonElement(Offer.serializer(), v.jsonObject.getValue("offer"))
            assertEquals(v.jsonObject.getValue("makes_sense").jsonPrimitive.boolean, offer.makesSense)
            fun commit(parent: String) = GitObject.parse(
                "tree ${"4".repeat(40)}\nparent $parent\nauthor A <a> 1 +0000\ncommitter A <a> 1 +0000\n\nnext\n".toByteArray(),
            )
            var batch = Batch.open(offer, commit("a".repeat(40)), "b".repeat(40), v.jsonObject.getValue("start").jsonPrimitive.long)
            assertEquals(v.jsonObject.getValue("opened").jsonPrimitive.int, batch.left)
            for (step in v.jsonObject.getValue("steps").jsonArray) {
                val at = step.jsonObject.getValue("at").jsonPrimitive.long
                val next = commit(step.text("parent")!!)
                val allowed = batch.allows(next, at)
                assertEquals("$offer $step", step.jsonObject.getValue("allowed").jsonPrimitive.boolean, allowed)
                if (allowed) batch = batch.signed(next, step.text("id")!!, at)
                assertEquals(step.jsonObject.getValue("left").jsonPrimitive.int, batch.left)
            }
        }
    }

    @Test
    fun whatThePcSealedOpensHereAndTheOtherWayRound() {
        val v = vectors.getValue("sealed")
        fun key(name: String) = v.strings(name).let { SoftKey.of(unb64(it[0]), unb64(it[1])) }
        val (pc, phone, browser) = listOf(key("pc"), key("phone"), key("browser"))

        val (request, commit) = Messages.openFromPc(phone, pc.public, v.bytes("request"))
        assertEquals("Desk PC", (request as ToPhone.Request).pc)
        assertEquals("the commit", String(commit))
        assertThrows(Malformed::class.java) { Messages.openFromPc(phone, browser.public, v.bytes("request")) }
        val changed = v.bytes("request").also { it[100] = (it[100] + 1).toByte() }
        assertThrows(Malformed::class.java) { Messages.openFromPc(phone, pc.public, changed) }

        val (answer, signature) = Messages.openFromPhone(pc, phone.public, v.bytes("answer"))
        assertEquals(64, signature.size)

        val invite = Invite.parse(vectors.getValue("link").text("text")!!)
        val hello = Messages.json.decodeFromJsonElement(Hello.serializer(), vectors.getValue("link").jsonObject.getValue("hello"))
        val label = "nod/2 link".toByteArray()
        val opened = Hpke.openPsk(pc, invite.secret, label, label, ByteArray(0), v.bytes("hello"))
        assertEquals(hello, Messages.unframe(Hello.serializer(), opened).first)

        val out = System.getProperty("nod.phone.bytes") ?: return
        val raw = GitObject.parse(list("objects")[0].bytes("raw")).raw
        val signer = SoftKey.generate()
        val signed = signer.sign(SshSig.toSign(raw))
        assertTrue(P256.verify(signer.public, SshSig.toSign(raw), signed))
        val made = buildJsonObject {
            put("request", b64(Messages.sealToPhone(pc, phone.public, request, commit)))
            put("answer", b64(Messages.sealToPc(phone, pc.public, answer, signature)))
            put("hello", b64(invite.answer(hello)))
            put("push", b64(WebPush.encrypt(browser.public, v.bytes("auth"), "a push".toByteArray())))
            put("signer", b64(signer.public))
            put("signature", b64(signed))
            put("armored", SshSig.armored(signer.public, signed))
            putJsonArray("events") {
                val body = "hi".toByteArray()
                add(Messages.json.encodeToJsonElement(Nostr.Event.serializer(), Nostr.toAddress(ByteArray(32) { 0x22 }, body, 1)))
                add(Messages.json.encodeToJsonElement(Nostr.Event.serializer(), Nostr.kept(Schnorr.Key.generate(), body, 1)))
            }
        }
        File(out).writeText(made.toString())
    }

    @Test
    fun derAndRawSignaturesAgree() {
        val key = SoftKey.generate()
        repeat(50) {
            val message = randomBytes(40)
            assertTrue(P256.verify(key.public, message, key.sign(message)))
        }
        assertThrows(Malformed::class.java) { P256.rawSignature(byteArrayOf(0x30, 2, 2, 5)) }
        assertThrows(Malformed::class.java) { P256.publicKey(ByteArray(65).also { it[0] = 4 }) }
    }
}
