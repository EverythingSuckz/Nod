package rocks.wrench.nod.ui

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import rocks.wrench.nod.linking.LinkFailure
import rocks.wrench.nod.protocol.Batch
import rocks.wrench.nod.protocol.BatchKind
import rocks.wrench.nod.protocol.FileChange
import rocks.wrench.nod.protocol.Flagged
import rocks.wrench.nod.protocol.GitObject
import rocks.wrench.nod.protocol.Kind
import rocks.wrench.nod.protocol.Offer
import rocks.wrench.nod.protocol.ToPhone
import rocks.wrench.nod.protocol.visible
import rocks.wrench.nod.requests.Pending
import rocks.wrench.nod.store.Outcome
import rocks.wrench.nod.update.Update

enum class Change { FEATURE, FIX, DOCS, TEST, SPEED, UPKEEP, UNDO, MERGE, TAG, OTHER }

object Format {
    private const val TITLE_CHARS = 140
    private const val ODD_LINES = 3

    fun pc(pending: Pending): String = visible(pending.request.pc)

    fun lead(pending: Pending): String {
        val request = pending.request
        if (request.test) return "A test from ${pc(pending)}"
        val who = request.by?.let(::visible) ?: "A program"
        val offer = request.offer
        val tag = pending.commit.tag
        return when {
            pending.commit.kind == Kind.TAG && tag != null -> "$who wants to sign the tag ${visible(tag)}"
            pending.commit.kind == Kind.TAG -> "$who wants to sign a tag"
            offer?.kind == BatchKind.REBASE && offer.total > 1 -> "$who wants to sign ${offer.step} of ${offer.total}"
            else -> "$who wants to sign a commit"
        }
    }

    // A notification has room for about 28 letters next to its timer.
    fun heading(pending: Pending): String = lead(pending).removeSuffix(" a commit")

    fun short(id: String) = id.take(7)

    private fun isCut(subject: String) = subject.length > TITLE_CHARS

    fun title(pending: Pending): String {
        val subject = visible(pending.commit.subject)
        return when {
            subject.isEmpty() -> "This ${pending.commit.kind.title} has no message"
            isCut(subject) -> subject.take(TITLE_CHARS) + "\u2026"
            else -> subject
        }
    }

    fun body(pending: Pending): String =
        visible(if (isCut(visible(pending.commit.subject))) pending.commit.message.trim() else pending.commit.body)

    fun by(commit: GitObject): String {
        val by = StringBuilder(visible(commit.author.name))
        if (commit.committer.name != commit.author.name || commit.committer.email != commit.author.email) {
            by.append(", committed by ${visible(commit.committer.name)}")
        }
        by.append(
            when {
                commit.kind == Kind.TAG -> ", on ${visible(commit.targetType ?: "commit")} ${short(commit.target)}"
                commit.parents.isEmpty() -> ", first commit"
                commit.parents.size == 1 -> ""
                else -> ", merging ${commit.parents.joinToString(" and ", transform = ::short)}"
            },
        )
        return by.toString()
    }

    private val PREFIX = Regex("""^([A-Za-z]+)(\([^)]*\))?!?:""")
    private val WORD = Regex("^[A-Za-z]+")

    fun prefix(title: String): Int = PREFIX.find(title)?.value?.length ?: 0

    fun change(commit: GitObject): Change {
        if (commit.kind == Kind.TAG) return Change.TAG
        if (commit.parents.size > 1) return Change.MERGE
        return when (WORD.find(commit.subject)?.value?.lowercase()) {
            "feat", "feature", "add", "adds" -> Change.FEATURE
            "fix", "fixes", "hotfix" -> Change.FIX
            "doc", "docs" -> Change.DOCS
            "test", "tests" -> Change.TEST
            "perf" -> Change.SPEED
            "refactor", "chore", "build", "ci", "style" -> Change.UPKEEP
            "revert" -> Change.UNDO
            else -> Change.OTHER
        }
    }

    fun odd(commit: GitObject): List<String> {
        val lines = commit.extra.map { "Also in it: ${visible(it)}" }
        if (lines.size <= ODD_LINES) return lines
        return lines.take(ODD_LINES - 1) + "And ${lines.size - ODD_LINES + 1} more unusual lines"
    }

    fun where(request: ToPhone.Request): String? {
        val repo = request.repo?.let(::visible) ?: return null
        return request.branch?.let { "$repo on ${visible(it)}" } ?: repo
    }

    fun type(path: String): String = path.substringAfterLast('/').substringAfterLast('.', "").take(4).uppercase(Locale.ENGLISH)

    fun files(count: Long): String = if (count == 1L) "1 file" else "$count files"

    // How many files the PC changed without naming them.
    fun moreFiles(files: List<FileChange>, changed: List<Long>?): Long {
        val all = changed?.get(0) ?: return 0
        return if (files.isEmpty()) 0 else (all - files.size).coerceAtLeast(0)
    }

    fun warnings(request: ToPhone.Request): Map<String, String> = buildMap {
        fun named(flagged: Flagged): String {
            val name = visible(flagged.file.substringAfterLast('/'))
            return if (flagged.count > 1) "$name and ${flagged.count - 1} more" else name
        }
        request.secret?.let { put("secret", if (it.count > 1) "Possible secrets in ${named(it)}" else "Possible secret in ${named(it)}") }
        request.workflow?.let {
            put("workflow", if (it.count > 1) "Changes GitHub workflows: ${named(it)}" else "Changes a GitHub workflow: ${named(it)}")
        }
        if (request.bare) put("bare", "The commit before this one is not signed.")
    }

    fun batchChip(offer: Offer): String = when {
        offer.kind == BatchKind.RUN -> "Include this run, up to ${offer.total}"
        offer.step <= 1 -> "Include all ${offer.remaining} in this rebase"
        else -> "Include the ${offer.remaining} left in this rebase"
    }

    fun approveLabel(offer: Offer?, on: Boolean, late: Boolean = false): String = when {
        late -> "Approve next try"
        offer == null || !on -> "Approve"
        offer.kind == BatchKind.RUN -> "Approve up to ${offer.total}"
        else -> "Approve all ${offer.remaining}"
    }

    fun confirmTitle(offer: Offer?, batch: Boolean): String = when {
        offer == null || !batch -> "Sign this?"
        offer.kind == BatchKind.RUN -> "Sign up to ${offer.total} commits in this run?"
        else -> "Sign all ${offer.remaining} commits?"
    }

    fun batchLeft(batch: Batch, pc: String): String {
        val commits = if (batch.left == 1) "1 more commit" else "${batch.left} more commits"
        return "Up to $commits from $pc"
    }

    fun ready(pcs: List<String>): String = when (pcs.size) {
        1 -> "Linked to ${pcs[0]}"
        2 -> "Linked to ${pcs[0]} and ${pcs[1]}"
        else -> "Linked to ${pcs.size} PCs"
    }

    fun late(pending: Pending): String = "${pc(pending)} stopped waiting. Approve it for the next try."

    fun secondsLeft(expiresAt: Long, now: Long): Long = ((expiresAt - now).coerceAtLeast(0) + 999) / 1000

    fun clock(until: Long, now: Long): String {
        val seconds = secondsLeft(until, now)
        return "%d:%02d".format(Locale.ENGLISH, seconds / 60, seconds % 60)
    }

    fun code(code: String): String = if (code.length == 6) "${code.take(3)} ${code.drop(3)}" else code

    fun outcome(outcome: String): String = when (outcome) {
        Outcome.APPROVED -> "Approved"
        Outcome.DENIED -> "Denied"
        Outcome.BATCH -> "Signed in a batch"
        Outcome.LATER -> "Approved for the next try"
        Outcome.RETRIED -> "Signed on the next try"
        Outcome.ELSEWHERE -> "Approved elsewhere"
        Outcome.DENIED_ELSEWHERE -> "Denied elsewhere"
        Outcome.STOPPED -> "Stopped on the PC"
        Outcome.EXPIRED -> "Not answered in time"
        Outcome.UNCONFIRMED -> "Sent, not confirmed"
        else -> outcome
    }

    fun update(update: Update): String = when (update) {
        Update.Unknown -> "Look for a new version."
        Update.Looking -> "Looking"
        Update.Newest -> "You have the newest Nod."
        is Update.Found -> "Nod ${update.release.version} is out"
        is Update.Fetching -> "Downloading Nod ${update.release.version}"
        is Update.Installing -> "Installing Nod ${update.release.version}"
    }

    fun date(epochMillis: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH).format(Instant.ofEpochMilli(epochMillis).atZone(zone))

    fun moment(epochMillis: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        DateTimeFormatter.ofPattern("EEE d MMM yyyy, HH:mm", Locale.ENGLISH).format(Instant.ofEpochMilli(epochMillis).atZone(zone))

    fun time(epochMillis: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): String {
        val at = Instant.ofEpochMilli(epochMillis).atZone(zone)
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        val clock = DateTimeFormatter.ofPattern("HH:mm", Locale.ENGLISH).format(at)
        return if (at.toLocalDate() == today) "Today $clock" else DateTimeFormatter.ofPattern("d MMM", Locale.ENGLISH).format(at) + " $clock"
    }

    fun failure(reason: LinkFailure): Pair<String, String> = when (reason) {
        LinkFailure.NOT_NOD -> "That is not a Nod code" to
            "Scan the one Nod shows on your PC."
        LinkFailure.OTHER_VERSION -> "This code is from another version of Nod" to
            "Update Nod on the PC and on this phone."
        LinkFailure.NO_SCREEN_LOCK -> "This phone has no screen lock" to
            "Set one in the phone's settings. It protects your key."
        LinkFailure.NO_PUSH_SERVICE -> "Nothing here can wake Nod" to
            "Install Google Play services, or a UnifiedPush app such as Sunup."
        LinkFailure.PUSH_FAILED -> "Could not set up requests" to
            "Check this phone's internet connection."
        LinkFailure.NO_RELAY -> "Could not reach your PC" to
            "Check this phone's internet connection, and any VPN or firewall."
        LinkFailure.TIMED_OUT -> "The PC did not answer" to
            "Choose Link a phone there again."
    }
}
