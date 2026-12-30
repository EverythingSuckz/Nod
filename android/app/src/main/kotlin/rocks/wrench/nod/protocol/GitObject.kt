package rocks.wrench.nod.protocol

data class Person(val name: String, val email: String, val time: Long, val zone: String)

enum class Kind(val title: String) { COMMIT("commit"), TAG("tag") }

// A commit or tag exactly as git hands it over: these are the bytes that get signed.
class GitObject private constructor(
    val raw: ByteArray,
    val kind: Kind,
    val target: String,
    val parents: List<String>,
    val author: Person,
    val committer: Person,
    val tag: String?,
    val targetType: String?,
    // Header lines Nod has no name for, such as `encoding`, kept so they are never hidden.
    val extra: List<String>,
    val message: String,
) {
    val subject: String get() = message.split('\n').map { it.tidy() }.firstOrNull { it.isNotEmpty() }.orEmpty()

    val body: String
        get() = message.split('\n').dropWhile { it.tidy().isEmpty() }.drop(1).joinToString("\n").tidy()

    val firstParent: String? get() = parents.firstOrNull()

    private val sha256Repo get() = target.length == 64

    fun signed(armored: String): ByteArray {
        if (kind == Kind.TAG) return raw + armored.toByteArray()
        val split = headEnd(raw) + 1
        val name = if (sha256Repo) "gpgsig-sha256" else "gpgsig"
        val header = name + armored.trimEnd('\n').split('\n').joinToString("") { " $it\n" }
        return concat(raw.copyOf(split), header.toByteArray(), raw.copyOfRange(split, raw.size))
    }

    fun signedId(armored: String): String {
        val bytes = signed(armored)
        val head = "${kind.title} ${bytes.size}\u0000".toByteArray()
        return hex(if (sha256Repo) sha256(head, bytes) else sha1(head, bytes))
    }

    // What stays the same when the same commit is tried again: everything but the two times.
    val contentKey: String by lazy {
        val people = listOf(author, committer).flatMap { listOf(it.name, it.email) }
        val fields = listOf("nod/2/content", kind.title, target, targetType.orEmpty(), tag.orEmpty(), parents.joinToString(" ")) +
            people + listOf(extra.joinToString("\n"), message)
        hex(sha256(*fields.map { it.toByteArray() }.flatMap { listOf(u32(it.size), it) }.toTypedArray()))
    }

    companion object {
        private fun notOurs() = Malformed("this is not a commit or a tag")

        private fun headEnd(raw: ByteArray): Int =
            (0 until raw.size - 1).firstOrNull { raw[it] == '\n'.code.toByte() && raw[it + 1] == '\n'.code.toByte() }
                ?: throw notOurs()

        private fun person(text: String): Person {
            val bad = Malformed("the author line is malformed")
            val open = text.indexOf('<')
            val close = text.lastIndexOf('>')
            if (open < 0 || close <= open) throw bad
            val rest = text.substring(close + 1).split { it.isSpace() }
            val zone = rest.getOrNull(1) ?: throw bad
            val zoneFits = zone.length == 5 && zone[0] in "+-" && zone.drop(1).all { it in '0'..'9' }
            if (rest.size != 2 || !zoneFits) throw bad
            return Person(text.substring(0, open).tidy(), text.substring(open + 1, close), rest[0].toLongOrNull() ?: throw bad, zone)
        }

        private fun String.split(at: (Char) -> Boolean): List<String> =
            fold(mutableListOf(StringBuilder())) { parts, c ->
                if (at(c)) parts.add(StringBuilder()) else parts.last().append(c)
                parts
            }.map { it.toString() }.filter { it.isNotEmpty() }

        private fun isId(text: String) = (text.length == 40 || text.length == 64) && text.all { it in '0'..'9' || it in 'a'..'f' }

        fun parse(raw: ByteArray): GitObject {
            val end = headEnd(raw)
            if (raw.any { it == 0.toByte() }) throw Malformed("the commit holds a zero byte")
            val headers = ArrayDeque<Pair<String, String>>()
            for (line in String(raw, 0, end, Charsets.UTF_8).split('\n')) {
                if (line.startsWith(' ')) {
                    val (name, value) = headers.removeLastOrNull() ?: throw notOurs()
                    headers.addLast(name to value + "\n" + line.substring(1))
                    continue
                }
                val space = line.indexOf(' ')
                if (space < 0) throw notOurs()
                headers.addLast(line.substring(0, space) to line.substring(space + 1))
            }
            fun take(name: String): String? = if (headers.firstOrNull()?.first == name) headers.removeFirst().second else null
            val message = String(raw, end + 2, raw.size - end - 2, Charsets.UTF_8)

            val tree = take("tree")
            val made = if (tree != null) {
                val parents = generateSequence { take("parent") }.toList()
                val author = person(take("author") ?: throw notOurs())
                val committer = person(take("committer") ?: throw notOurs())
                val known = setOf("tree", "parent", "author", "committer", "gpgsig", "gpgsig-sha256")
                if (headers.any { it.first in known }) throw Malformed("the commit has a header in the wrong place")
                val extra = headers.map { (name, value) -> "$name $value" }
                GitObject(raw, Kind.COMMIT, tree, parents, author, committer, null, null, extra, message)
            } else {
                val target = take("object") ?: throw notOurs()
                val type = take("type") ?: throw notOurs()
                val tag = take("tag") ?: throw notOurs()
                val tagger = person(take("tagger") ?: throw notOurs())
                if (headers.isNotEmpty()) throw Malformed("the tag has a header Nod does not know")
                GitObject(raw, Kind.TAG, target, emptyList(), tagger, tagger, tag, type, emptyList(), message)
            }
            val ids = made.parents + made.target
            if (!ids.all { isId(it) && it.length == made.target.length }) {
                throw Malformed("the commit names an object by a malformed ID")
            }
            return made
        }
    }
}

// The same characters Rust calls white space, so both sides cut the same ones off.
private fun Char.isSpace() = this == ' ' || this in '\t'..'\r' || this in "\u0085\u00A0\u1680\u2028\u2029\u202F\u205F\u3000" ||
    this in '\u2000'..'\u200A'

fun String.tidy() = trim { it.isSpace() }

private fun isHidden(c: Int, before: Int?): Boolean = when (c) {
    '\n'.code, '\t'.code -> false
    0x200D -> before == null || before < 0x2190
    0x00AD, 0x034F, 0x061C, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x3164, 0xFEFF, 0xFFA0 -> true
    in 0x180B..0x180F, in 0x200B..0x200F, in 0x2028..0x202E, in 0x2060..0x206F -> true
    in 0xFFF0..0xFFFB, in 0xE0000..0xE0FFF -> true
    else -> Character.isISOControl(c)
}

// Characters that would not show, or would reorder the ones around them, are written out.
fun visible(text: String): String {
    val out = StringBuilder()
    var before: Int? = null
    text.replace("\r\n", "\n").codePoints().forEach { c ->
        if (isHidden(c, before)) out.append("[U+%04X]".format(c)) else out.appendCodePoint(c)
        before = c
    }
    return out.toString()
}
