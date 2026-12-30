package rocks.wrench.nod.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHeightIsEqualTo
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import rocks.wrench.nod.linking.LinkFailure
import rocks.wrench.nod.linking.LinkState
import rocks.wrench.nod.protocol.BatchKind
import rocks.wrench.nod.protocol.Bytes
import rocks.wrench.nod.protocol.Flagged
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.Offer
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.push.Buzz
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.store.HistoryEntry
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.ui.theme.NodTheme
import rocks.wrench.nod.update.Release
import rocks.wrench.nod.update.Update

private const val PARENT = "3f9c21e0000000000000000000000000000000aa"

@RunWith(AndroidJUnit4::class)
class ScreensTest {
    @get:Rule
    val compose = createComposeRule()

    private val full = ToPhone.Request(
        id = Bytes(ByteArray(16)), at = 1, ttl = 120, pc = "DESKTOP", by = "Claude Code", repo = "Nod", branch = "main",
        files = listOf("src/client.ts"), changed = listOf(1, 38, 12), reply = Bytes(ByteArray(32)), relays = emptyList(),
    )
    private val commit = GitObject.parse(
        "tree $PARENT\nparent $PARENT\nauthor Alex <a@example.com> 1 +0000\ncommitter Alex <a@example.com> 1 +0000\n\nAdd flow\n\nAll of it.\n".toByteArray(),
    )

    private class Seen {
        val approved = mutableListOf<Boolean>()
        var denied = 0
        var hidden = 0
        val reasons = mutableListOf<String?>()
        var lapsed = 0
    }

    private fun show(request: ToPhone.Request, busy: Boolean = false, time: () -> Long = { 1_000L }): Seen {
        val seen = Seen()
        compose.setContent {
            NodTheme {
                PromptCard(
                    pending = Pending("test", request, commit, arrivedAt = 1_000L),
                    busy = busy,
                    onApprove = { seen.approved += it },
                    onDeny = { why ->
                        seen.denied++
                        seen.reasons += why
                    },
                    onLapse = { seen.lapsed++ },
                    now = time,
                    onHide = { seen.hidden++ },
                )
            }
        }
        return seen
    }

    @Test
    fun a_request_shows_the_commit_and_what_the_pc_says() {
        show(full)
        compose.onNodeWithTag("prompt-title").assertTextEquals("Claude Code wants to sign a commit")
        compose.onNodeWithTag("prompt-subject").assertTextEquals("Add flow")
        compose.onNodeWithTag("prompt-body").assertTextEquals("All of it.")
        compose.onNodeWithTag("prompt-by").assertTextEquals("Alex")
        compose.onNodeWithTag("prompt-reported").assertContentDescriptionEquals("Reported by DESKTOP")
        compose.onNodeWithTag("prompt-repo").assertContentDescriptionEquals("Repository Nod")
        compose.onNodeWithTag("prompt-branch").assertContentDescriptionEquals("Branch main")
        compose.onNodeWithTag("prompt-counts").assertContentDescriptionEquals("38 lines added, 12 removed")
        compose.onNodeWithText("src/client.ts").assertIsDisplayed()
        compose.onNodeWithTag("prompt-countdown").assertTextEquals("2:00")
    }

    @Test
    fun details_a_request_lacks_leave_no_empty_rows() {
        show(full.copy(by = null, repo = null, branch = null, files = emptyList(), changed = null))
        compose.onNodeWithTag("prompt-title").assertTextEquals("A program wants to sign a commit")
        compose.onNodeWithTag("prompt-reported").assertContentDescriptionEquals("Reported by DESKTOP")
        for (tag in listOf("prompt-repo", "prompt-branch", "prompt-counts", "batch")) compose.onNodeWithTag(tag).assertDoesNotExist()
    }

    @Test
    fun approve_and_deny_report_back() {
        val seen = show(full)
        compose.onNodeWithTag("deny").performClick()
        compose.onNodeWithTag("approve").performClick()
        assertEquals(1, seen.denied)
        assertEquals(listOf(false), seen.approved)
    }

    @Test
    fun the_cross_answers_nothing_and_works_while_an_answer_is_sent() {
        val seen = show(full, busy = true)
        compose.onNodeWithTag("hide").assertIsDisplayed().assertContentDescriptionEquals("Hide without answering").performClick()
        assertEquals(1, seen.hidden)
        assertEquals(0, seen.denied)
        assertEquals(emptyList<Boolean>(), seen.approved)
    }

    @Test
    fun a_card_on_a_page_has_no_cross() {
        compose.setContent { NodTheme { PromptCard(Pending("test", full, commit, 1_000L), false, {}, {}, {}, now = { 1_000L }) } }
        compose.onNodeWithTag("deny").assertIsDisplayed()
        compose.onNodeWithTag("hide").assertDoesNotExist()
    }

    @Test
    fun a_no_can_carry_a_reason() {
        val seen = show(full)
        compose.onNodeWithTag("why-text").assertDoesNotExist()
        compose.onNodeWithTag("why").performClick()
        compose.onNodeWithTag("why-text").performImeAction()
        assertEquals("an empty reason is not sent from the keyboard", 0, seen.denied)
        compose.onNodeWithTag("why-text").performTextInput(" Split it ")
        compose.onNodeWithTag("why-text").performImeAction()
        compose.onNodeWithTag("why-text").performTextInput("x".repeat(400))
        compose.onNodeWithTag("deny").performClick()
        assertEquals("Split it", seen.reasons[0])
        assertTrue(seen.reasons[1]!!.length <= 300)
        compose.onNodeWithTag("why").performClick()
        compose.onNodeWithTag("why-text").assertDoesNotExist()
        compose.onNodeWithTag("deny").performClick()
        assertEquals("a reason put away is not sent", null, seen.reasons[2])
    }

    @Test
    fun a_no_with_an_empty_reason_is_a_plain_no() {
        val seen = show(full)
        compose.onNodeWithTag("why").performClick()
        compose.onNodeWithTag("why-text").assertIsDisplayed()
        compose.onNodeWithTag("deny").performClick()
        assertEquals(listOf<String?>(null), seen.reasons)
    }

    @Test
    fun nobody_is_told_why_once_the_pc_stopped_waiting_or_in_a_test() {
        var request by mutableStateOf(full.copy(ttl = 1))
        compose.setContent {
            NodTheme { PromptCard(Pending("test", request, commit, 1_000L), false, {}, {}, {}, now = { 12_000L }) }
        }
        compose.onNodeWithTag("deny").assertIsDisplayed()
        compose.onNodeWithTag("why").assertDoesNotExist()
        request = full.copy(id = Bytes(ByteArray(16) { 1 }), test = true)
        compose.onNodeWithTag("deny").assertIsDisplayed()
        compose.onNodeWithTag("why").assertDoesNotExist()
    }

    @Test
    fun the_floating_card_keeps_its_buttons_on_a_short_screen() {
        val long = GitObject.parse((String(commit.raw) + "More of it.\n".repeat(40)).toByteArray())
        compose.setContent {
            NodTheme {
                Box(Modifier.height(300.dp)) {
                    PromptCard(Pending("test", full, long, 1_000L), false, {}, {}, {}, now = { 1_000L }, bare = true)
                }
            }
        }
        compose.onNodeWithTag("approve").assertIsDisplayed()
        compose.onNodeWithTag("deny").assertIsDisplayed()
        compose.onNodeWithTag("prompt-title").assertIsDisplayed()
        compose.onNodeWithTag("approve").assertHeightIsEqualTo(56.dp)
    }

    private val many = full.copy(
        files = (1..40).map { "src/part/file$it.ts" },
        lines = (1..40L).map { listOf(it, 0L) },
        changed = listOf(41, 820, 0),
    )

    @Test
    fun every_file_can_be_read_without_losing_the_buttons() {
        show(many)
        compose.onAllNodesWithTag("file").assertCountEquals(3)
        compose.onNodeWithText("src/part/file4.ts").assertDoesNotExist()
        compose.onNodeWithText("All 41 files").performClick()
        compose.onNodeWithTag("prompt-details").performScrollToNode(hasText("src/part/file40.ts"))
        compose.onNodeWithTag("prompt-details").performScrollToNode(hasText("and 1 file more"))
        compose.onNodeWithTag("approve").assertIsDisplayed()
        compose.onNodeWithTag("prompt-countdown").assertIsDisplayed()
        compose.onNodeWithText("Show fewer").performClick()
        compose.onNodeWithText("src/part/file40.ts").assertDoesNotExist()
    }

    @Test
    fun the_files_scroll_in_one_piece_with_the_commit() {
        show(many)
        compose.onNodeWithText("All 41 files").performClick()
        compose.onNodeWithTag("prompt-details").performScrollToNode(hasText("src/part/file40.ts"))
        compose.onNodeWithTag("prompt-subject").assertDoesNotExist()
        compose.onNodeWithTag("prompt-title").assertIsDisplayed()
        compose.onNodeWithTag("deny").assertIsDisplayed()
        compose.onNodeWithText("Show fewer").performClick()
        compose.onNodeWithTag("prompt-details").performScrollToNode(hasTestTag("prompt-subject"))
        compose.onNodeWithTag("prompt-subject").assertIsDisplayed()
    }

    @Test
    fun a_long_card_stays_within_its_height_on_a_page_that_scrolls() {
        compose.setContent {
            NodTheme {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    PromptCard(Pending("test", many, commit, 1_000L), false, {}, {}, {}, Modifier.heightIn(max = 500.dp), now = { 1_000L })
                }
            }
        }
        compose.onNodeWithText("All 41 files").performClick()
        compose.onNodeWithTag("prompt").assertHeightIsEqualTo(500.dp)
        compose.onNodeWithTag("approve").assertIsDisplayed()
    }

    @Test
    fun a_warning_stays_above_a_long_list_of_files() {
        show(many.copy(bare = true, secret = Flagged("app/.env", 1), workflow = Flagged(".github/workflows/release.yml", 2)))
        compose.onNodeWithText("All 41 files").performClick()
        compose.onNodeWithTag("prompt-secret").assertIsDisplayed().assertTextEquals("Possible secret in .env")
        compose.onNodeWithTag("prompt-workflow").assertIsDisplayed()
        compose.onNodeWithTag("prompt-bare").assertIsDisplayed()
    }

    @Test
    fun a_vibration_is_chosen_with_one_tap() {
        var chosen by mutableStateOf(Buzz.DEFAULT)
        compose.setContent { NodTheme { BuzzRow(0, 1, chosen) { chosen = it } } }
        compose.onNodeWithTag("buzz-SHORT").assertIsOn()
        compose.onNodeWithTag("buzz-LONG").performClick()
        compose.onNodeWithTag("buzz-LONG").assertIsOn()
        compose.onNodeWithTag("buzz-SHORT").assertIsOff()
    }

    @Test
    fun a_past_request_opens_with_all_its_files() {
        val entry = HistoryEntry(
            at = 1_766_480_000_000, outcome = Outcome.APPROVED, pcName = "DESKTOP", subject = "feat: add flow", repo = "Nod", branch = "main",
            body = "All of it.", author = "Alex", program = "Claude Code", files = many.changes, changed = many.changed, commit = PARENT,
        )
        compose.setContent { NodTheme { Details(entry) {} } }
        compose.onNodeWithTag("details-outcome").assertTextEquals("Approved")
        compose.onNodeWithTag("details-subject").assertTextEquals("feat: add flow")
        compose.onNodeWithTag("details-commit").assertContentDescriptionEquals("Signed as 3f9c21e")
        compose.onNodeWithTag("details").performScrollToNode(hasText("41 files"))
        compose.onNodeWithTag("details").performScrollToNode(hasText("file40.ts"))
    }

    @Test
    fun a_past_no_says_why() {
        compose.setContent { NodTheme { Details(HistoryEntry(1, Outcome.DENIED, "DESKTOP", why = "Split it")) {} } }
        compose.onNodeWithTag("details-why").assertContentDescriptionEquals("You said: Split it")
    }

    @Test
    fun a_past_request_from_an_older_nod_still_opens() {
        compose.setContent { NodTheme { Details(HistoryEntry(1, Outcome.DENIED, "DESKTOP")) {} } }
        compose.onNodeWithTag("details-subject").assertTextEquals("No message")
        for (tag in listOf("details-commit", "details-repo", "details-why", "prompt-counts", "file")) compose.onNodeWithTag(tag).assertDoesNotExist()
    }

    @Test
    fun a_licence_opens_when_its_line_is_tapped() {
        compose.setContent { NodTheme { Licences {} } }
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Abseil", substring = true).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithText("Apache License", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Abseil", substring = true).performClick()
        compose.onNodeWithTag("licences-text").performScrollToNode(hasText("Apache License", substring = true))
    }

    @Test
    fun a_batch_is_approved_only_when_chosen() {
        val seen = show(full.copy(offer = Offer(BatchKind.REBASE, 1, 10)))
        compose.onNodeWithText("Include all 10 in this rebase").assertIsDisplayed()
        compose.onNodeWithTag("approve").performClick()
        compose.onNodeWithTag("batch").performClick()
        compose.onNodeWithText("Approve all 10").assertIsDisplayed()
        compose.onNodeWithTag("approve").performClick()
        assertEquals(listOf(false, true), seen.approved)
    }

    @Test
    fun the_buttons_are_off_while_an_answer_is_being_sent() {
        val seen = show(full, busy = true)
        compose.onNodeWithTag("approve").assertIsNotEnabled()
        compose.onNodeWithTag("deny").assertIsNotEnabled()
        compose.onNodeWithTag("approve").performClick()
        assertTrue(seen.approved.isEmpty())
    }

    @Test
    fun a_late_request_can_still_be_approved_for_the_next_try() {
        var time by mutableLongStateOf(1_000L)
        val seen = show(full.copy(ttl = 10, offer = Offer(BatchKind.REBASE, 1, 10))) { time }
        compose.onNodeWithTag("prompt-countdown").assertTextEquals("0:10")
        time = 12_000L
        compose.waitUntil(5_000) { seen.lapsed == 1 }
        compose.onNodeWithTag("prompt-late").assertIsDisplayed()
        compose.onNodeWithTag("batch").assertDoesNotExist()
        compose.onNodeWithText("Approve next try").assertIsDisplayed()
        compose.onNodeWithTag("approve").performClick()
        assertEquals(listOf(false), seen.approved)
    }

    private fun link(state: LinkState): MutableList<String> {
        val calls = mutableListOf<String>()
        compose.setContent {
            NodTheme {
                LinkSheet(state, onStop = { calls += "stop" }, onRetry = { calls += "retry" }) { Text("camera here") }
            }
        }
        return calls
    }

    @Test
    fun the_first_step_is_the_camera() {
        link(LinkState.Idle)
        compose.onNodeWithText("Scan the code on your PC").assertIsDisplayed()
        compose.onNodeWithText("camera here").assertIsDisplayed()
    }

    @Test
    fun the_number_is_shown_in_two_groups_and_can_be_left() {
        val calls = link(LinkState.Comparing("042917", "DESKTOP"))
        compose.onNodeWithTag("link-code").assertTextEquals("042 917")
        compose.onNodeWithTag("link-cancel").performClick()
        assertEquals(listOf("stop"), calls)
    }

    @Test
    fun a_failed_link_says_what_to_do_next() {
        val calls = link(LinkState.Failed(LinkFailure.TIMED_OUT))
        compose.onNodeWithTag("link-failed").assertIsDisplayed()
        compose.onNodeWithTag("scan-again").performClick()
        compose.onNodeWithText("Close").performClick()
        assertEquals(listOf("retry", "stop"), calls)
    }

    @Test
    fun a_new_version_is_offered_until_it_is_being_fetched() {
        val release = Release("0.2.0", "Nod.apk", 1, "")
        var state by mutableStateOf<Update>(Update.Newest)
        var asked = 0
        compose.setContent { NodTheme { UpdateCard(state) { asked++ } } }
        compose.onNodeWithTag("update").assertDoesNotExist()
        state = Update.Found(release)
        compose.onNodeWithText("Nod 0.2.0 is out").assertIsDisplayed()
        compose.onNodeWithTag("get-update").performClick()
        assertEquals(1, asked)
        state = Update.Fetching(release, 40)
        compose.onNodeWithText("Downloading Nod 0.2.0").assertIsDisplayed()
        compose.onNodeWithTag("get-update").assertDoesNotExist()
    }

    @Test
    fun a_phone_with_no_links_offers_one_button_to_scan() {
        var scans = 0
        compose.setContent { NodTheme { Unlinked(onScan = { scans++ }) } }
        compose.onNodeWithTag("scan").performClick()
        assertEquals(1, scans)
    }

    @Test
    fun the_history_is_cleared_only_after_a_second_yes() {
        var cleared = 0
        compose.setContent { NodTheme { ClearHistory { cleared++ } } }
        compose.onNodeWithTag("clear-history").performClick()
        compose.onNodeWithText("Cancel").performClick()
        compose.onNodeWithTag("clear-confirm").assertDoesNotExist()
        assertEquals(0, cleared)
        compose.onNodeWithTag("clear-history").performClick()
        compose.onNodeWithTag("clear-confirm").performClick()
        compose.onNodeWithTag("clear-confirm").assertDoesNotExist()
        assertEquals(1, cleared)
    }
}
