package rocks.wrench.nod.ui

import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import rocks.wrench.nod.linking.LinkFailure
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.BatchKind
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Flagged
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.Offer
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.requests.liveFirst
import rocks.wrench.nod.store.Outcome

private const val PARENT = "3f9c21e0000000000000000000000000000000aa"

class FormatTest {
    private val facts = ToPhone.Request(
        id = Bytes(ByteArray(16)), at = 1_000, ttl = 110, pc = "DESKTOP", by = "Claude Code", repo = "Nod", branch = "main",
        files = listOf("src/client.ts", "src/auth.ts"), changed = listOf(4, 38, 12), reply = Bytes(ByteArray(32)), relays = emptyList(),
    )

    private fun commit(message: String, parents: List<String> = listOf(PARENT), author: String = "Alex", extra: String = ""): GitObject {
        val lines = parents.joinToString("") { "parent $it\n" }
        return GitObject.parse(
            ("tree $PARENT\n${lines}author $author <$author@example.com> 1766480000 +0000\n" +
                "committer Alex <Alex@example.com> 1766480000 +0000\n$extra\n$message").toByteArray(),
        )
    }

    private fun pending(commit: GitObject = commit("fix: stop the retry loop\n\nGive up after the first 401.\n"), request: ToPhone.Request = facts) =
        Pending("one", request, commit, arrivedAt = 1_000_000)

    @Test
    fun a_commit_reads_as_it_does_on_the_pc() {
        val pending = pending()
        assertEquals("Claude Code wants to sign a commit", Format.lead(pending))
        assertEquals("Claude Code wants to sign", Format.heading(pending))
        assertEquals("fix: stop the retry loop", Format.title(pending))
        assertEquals("Give up after the first 401.", Format.body(pending))
        assertEquals("Alex", Format.by(pending.commit))
        assertEquals(2L, Format.moreFiles(pending.files, facts.changed))
    }

    @Test
    fun missing_details_are_left_out_not_shown_blank() {
        val bare = facts.copy(by = null, repo = null, branch = null, files = emptyList(), changed = null)
        assertEquals("A program wants to sign a commit", Format.lead(pending(request = bare)))
        assertNull(Format.where(bare))
        assertEquals(0L, Format.moreFiles(emptyList(), listOf(4, 38, 12)))
        assertEquals(0L, Format.moreFiles(pending().files, null))
        assertEquals("Nod", Format.where(facts.copy(branch = null)))
        assertEquals("This commit has no message", Format.title(pending(commit("\n"))))
    }

    @Test
    fun who_and_what_it_builds_on_come_from_the_commit() {
        assertEquals("Alex, first commit", Format.by(commit("x", emptyList())))
        assertEquals("Alex, merging 3f9c21e and 3f9c21e", Format.by(commit("x", listOf(PARENT, PARENT))))
        assertEquals("Sam, committed by Alex", Format.by(commit("x", author = "Sam")))
        val tag = GitObject.parse("object $PARENT\ntype commit\ntag v1.2.0\ntagger Alex <a@b> 1766480000 +0000\n\nRelease\n".toByteArray())
        assertEquals("Claude Code wants to sign the tag v1.2.0", Format.lead(pending(tag)))
        assertEquals("Alex, on commit 3f9c21e", Format.by(tag))
    }

    @Test
    fun a_request_a_pc_still_waits_for_is_shown_above_the_late_ones() {
        val (old, older, live) = listOf(1_000_000L, 2_000_000L, 9_000_000L).map { Pending("one", facts, commit("x"), arrivedAt = it) }
        assertEquals(listOf(live, old, older), listOf(old, older, live).liveFirst(9_001_000))
    }

    @Test
    fun the_picture_follows_the_kind_of_change() {
        fun of(message: String, parents: List<String> = listOf(PARENT)) = Format.change(commit(message, parents))
        assertEquals(Change.FEATURE, of("feat(ui): add a ring"))
        assertEquals(Change.FEATURE, of("Add a ring"))
        assertEquals(Change.FIX, of("fix!: stop"))
        assertEquals(Change.DOCS, of("docs: say how"))
        assertEquals(Change.MERGE, of("fix: stop", listOf(PARENT, PARENT)))
        assertEquals(Change.OTHER, of("Prefix the names"))
        assertEquals(9, Format.prefix("feat(ui): add a ring"))
        assertEquals(0, Format.prefix("Add a ring: the second"))
        assertEquals(listOf("TS", "GRAD", "", ""), listOf("src/a.ts", "app/b.gradle", "Makefile", "a.b/LICENSE").map(Format::type))
    }

    @Test
    fun nothing_in_the_commit_is_kept_from_the_owner() {
        assertEquals(listOf("Also in it: encoding latin1"), Format.odd(commit("x", extra = "encoding latin1\n")))
        val many = (1..5).joinToString("") { "x-$it y\n" }
        assertEquals(listOf("Also in it: x-1 y", "Also in it: x-2 y", "And 3 more unusual lines"), Format.odd(commit("x", extra = many)))
        assertEquals("ab[U+202E]cd", Format.title(pending(commit("ab\u202Ecd"))))
        val long = "word ".repeat(60).trim()
        assertTrue(Format.title(pending(commit(long))).endsWith("\u2026"))
        assertEquals("a headline that was cut is read in full below", long, Format.body(pending(commit(long))))
    }

    @Test
    fun what_is_worth_a_second_look_is_named() {
        val risky = facts.copy(secret = Flagged("app/.env", 1), workflow = Flagged(".github/workflows/release.yml", 1), bare = true)
        assertEquals(
            listOf("Possible secret in .env", "Changes a GitHub workflow: release.yml", "The commit before this one is not signed."),
            Format.warnings(risky).values.toList(),
        )
        val more = facts.copy(secret = Flagged("a\u202eb", 3), workflow = Flagged("x/ci.yml", 2))
        assertEquals(
            listOf("Possible secrets in a[U+202E]b and 2 more", "Changes GitHub workflows: ci.yml and 1 more"),
            Format.warnings(more).values.toList(),
        )
        assertTrue(Format.warnings(facts.copy(bare = false)).isEmpty())
    }

    @Test
    fun a_test_request_says_so() {
        assertEquals("A test from DESKTOP", Format.lead(pending(request = facts.copy(test = true, by = "Nod"))))
    }

    @Test
    fun a_batch_says_how_far_an_approval_reaches() {
        val first = Offer(BatchKind.REBASE, 1, 10)
        val fourth = Offer(BatchKind.REBASE, 4, 10)
        val run = Offer(BatchKind.RUN, 0, 25)
        assertEquals("Claude Code wants to sign 4 of 10", Format.lead(pending(request = facts.copy(offer = fourth))))
        assertEquals("Include all 10 in this rebase", Format.batchChip(first))
        assertEquals("Include the 7 left in this rebase", Format.batchChip(fourth))
        assertEquals("Include this run, up to 25", Format.batchChip(run))
        assertEquals("Approve", Format.approveLabel(fourth, on = false))
        assertEquals("Approve all 7", Format.approveLabel(fourth, on = true))
        assertEquals("Approve up to 25", Format.approveLabel(run, on = true))
        assertEquals("Approve next try", Format.approveLabel(null, on = false, late = true))
        assertEquals("Sign this?", Format.confirmTitle(null, batch = false))
        assertEquals("Sign all 7 commits?", Format.confirmTitle(fourth, batch = true))
        assertEquals("Up to 24 more commits from DESKTOP", Format.batchLeft(Batch(BatchKind.RUN, 24, 0, 0, emptyList()), "DESKTOP"))
        assertEquals("Up to 1 more commit from DESKTOP", Format.batchLeft(Batch(BatchKind.RUN, 1, 0, 0, emptyList()), "DESKTOP"))
    }

    @Test
    fun the_countdown_rounds_up_and_never_goes_negative() {
        assertEquals("2:00", Format.clock(120_000, 0))
        assertEquals("1:01", Format.clock(120_000, 59_001))
        assertEquals("0:01", Format.clock(120_000, 119_999))
        assertEquals("0:00", Format.clock(120_000, 130_000))
        assertEquals("14:05", Format.clock(900_000, 55_000))
        assertEquals("0:09", Format.clock(900_000, 891_500))
    }

    @Test
    fun the_time_a_push_took_is_already_spent() {
        fun left(at: Long) = pending(request = facts.copy(at = at)).expiresAt - 1_000_000
        assertEquals(110_000, left(1_000))
        assertEquals(100_000, left(990))
        assertEquals(110_000, left(1_200))
        assertEquals(110_000, left(700))
    }

    @Test
    fun every_ending_and_failure_has_words() {
        val outcomes = listOf(
            Outcome.APPROVED, Outcome.DENIED, Outcome.BATCH, Outcome.LATER, Outcome.RETRIED, Outcome.ELSEWHERE,
            Outcome.DENIED_ELSEWHERE, Outcome.STOPPED, Outcome.EXPIRED, Outcome.UNCONFIRMED,
        )
        for (outcome in outcomes) assertTrue(outcome, Format.outcome(outcome).first().isUpperCase())
        for (reason in LinkFailure.entries) {
            val (what, next) = Format.failure(reason)
            assertTrue(what.isNotEmpty() && next.endsWith("."))
        }
    }

    @Test
    fun the_home_screen_names_who_may_ask() {
        assertEquals("Linked to DESKTOP", Format.ready(listOf("DESKTOP")))
        assertEquals("Linked to DESKTOP and LAPTOP", Format.ready(listOf("DESKTOP", "LAPTOP")))
        assertEquals("Linked to 3 PCs", Format.ready(listOf("A", "B", "C")))
    }

    @Test
    fun codes_dates_and_times() {
        val utc = ZoneId.of("UTC")
        assertEquals("042 917", Format.code("042917"))
        assertEquals("23 Dec 2025", Format.date(1_766_480_000_000, utc))
        assertEquals("Tue 23 Dec 2025, 08:53", Format.moment(1_766_480_000_000, utc))
        assertEquals(listOf("1 file", "12 files"), listOf(1L, 12L).map(Format::files))
        assertEquals("Today 08:53", Format.time(1_766_480_000_000, 1_766_490_000_000, utc))
        assertEquals("23 Dec 08:53", Format.time(1_766_480_000_000, 1_766_600_000_000, utc))
    }
}
