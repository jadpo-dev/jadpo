package dev.jadpo.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.foundation.lazy.LazyListState
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** One page someone has open, and what they have typed on it. */
class Entry(at: String) {
    var at by mutableStateOf(at)
    var page by mutableStateOf<JSONObject?>(null)

    /** Why the last thing asked of the site came to nothing. */
    var trouble by mutableStateOf<Trouble?>(null)

    /** The place of what has been sent and not been answered. */
    var busy by mutableStateOf<String?>(null)
    var loading by mutableStateOf(false)

    /** The place of the button whose questions are open. */
    var asking by mutableStateOf<String?>(null)
    val answers = mutableStateMapOf<String, List<Sent>>()
    val files = mutableStateMapOf<String, Chosen>()
    val scroll = LazyListState()

    /** Which reading of the page is the last, since an earlier one may be answered later. */
    internal var reading = 0

    fun forget(place: String) {
        for (key in answers.keys.filter { it.startsWith("$place ") }) answers.remove(key)
        for (key in files.keys.filter { it.startsWith("$place ") }) files.remove(key)
    }

    /** Whether it is there to be filled in, so nobody goes back to it once it is done with. */
    val isForm: Boolean
        get() = page?.all("parts").orEmpty().any { it.text("kind") == "form" }
}

/** What a button or a form is told apart from the others on its page by, however often the page is read. */
fun placeOf(sends: List<Sent>): String =
    encoded(sends.filter { it.first != "_key" && it.first != "_csrf" && it.first != "_asked" }).ifEmpty { "form" }

/**
 * The pages that are open, the last on top, and everything that is asked of
 * the site. It is used on one thread, and asks on `away`.
 */
class Pages(
    private val site: Site,
    private val keeps: Keeps,
    private val start: String,
    private val scope: CoroutineScope,
    private val away: CoroutineDispatcher,
) {
    val open = mutableStateListOf<Entry>()

    /** What to say that the last press did. */
    var done by mutableStateOf<String?>(null)

    /** An address to open outside the app. */
    var leaves by mutableStateOf<String?>(null)

    val top: Entry? get() = open.lastOrNull()

    fun begin() {
        if (open.isEmpty()) open(start)
    }

    /** Opens the page at `to` on top of the others, or another site's outside the app. */
    fun open(to: String) {
        if (!isHere(to)) {
            if (to.startsWith("https://") || to.startsWith("http://")) leaves = to
            return
        }
        // Somewhere on the page that is open already.
        val at = to.substringBefore('#')
        if (top?.at == at) return read(top!!)
        val entry = Entry(at)
        open.add(entry)
        read(entry)
    }

    /**
     * Opens the page at `to`, which a link somewhere else leads to. The page
     * open already is read again when it is the one, such as after paying for it.
     */
    fun arrive(to: String) {
        val now = top
        if (now != null && now.busy == null && pathOf(now.at) == pathOf(to.substringBefore('#'))) turn(now, to)
        else open(to)
    }

    /** Opens `to` outside the app, where a page of the site's own is as the web has it. */
    fun outside(to: String) {
        leaves = site.whole(to)
    }

    /** Opens the page at `to` in place of the one open, which it is another way to see. */
    fun turn(entry: Entry, to: String) {
        if (!isHere(to)) return open(to)
        entry.at = to.substringBefore('#')
        read(entry)
    }

    /** Opens the page at `to` with nothing under it. */
    fun home(to: String = start) {
        open.clear()
        open(to)
    }

    fun back() {
        open.removeLastOrNull()
        top?.let { read(it, quiet = true) }
    }

    /** Reads the page again. `quiet` is when nobody asked for that, who isn't told if it can't be. */
    fun read(entry: Entry, quiet: Boolean = false) {
        if (entry.busy != null) return
        val reading = ++entry.reading
        val at = entry.at
        if (!quiet || entry.page == null) entry.loading = true
        scope.launch {
            val answer = asked { site.get(at) }
            if (entry.reading != reading || entry !in open) return@launch
            entry.loading = false
            when (answer) {
                is Answer.Shown -> {
                    if (quiet && !answer.well && entry.page != null) return@launch
                    entry.trouble = null
                    entry.page = answer.page
                    if (entry.asking == null) entry.asking = askedAgain(answer.page)
                    answer.page.text("done")?.let { done = it }
                }
                is Answer.Failed -> if (!quiet || entry.page == null) entry.trouble = answer.why
                is Answer.SignIn -> {
                    if (entry === top) signIn(entry, answer.at)
                }
                is Answer.Onward -> {
                    open.remove(entry)
                    onward(null, answer)
                }
            }
        }
    }

    /** What `ask` answers, again with nobody signed in when that is over. */
    private suspend fun asked(ask: () -> Answer): Answer {
        val token = keeps.token
        val answer = withContext(away) { ask() }
        if (answer !is Answer.SignIn || token == null) return answer
        if (keeps.token == token) keeps.token = null
        return withContext(away) { ask() }
    }

    /** Opens the page that signs someone in, over `entry` if there was anything of it to see. */
    private fun signIn(entry: Entry, at: String) {
        if (entry.page == null) open.remove(entry)
        if (top?.at == at) return
        open(at)
    }

    /**
     * Sends `all` from what is at `place` on `entry`, to the page's own
     * address or to `to`. `button` is the one pressed, if it was one.
     */
    fun send(
        entry: Entry,
        place: String,
        all: List<Sent>,
        files: Map<String, Chosen> = emptyMap(),
        to: String? = null,
        button: JSONObject? = null,
    ) {
        if (entry.busy != null) return
        entry.busy = place
        entry.trouble = null
        entry.reading++
        entry.loading = false
        val before = entry.page
        val shown = before?.let { page -> button?.let { atOnce(page, it) } }
        if (shown != null) entry.page = shown
        scope.launch {
            val token = keeps.token
            val answer = withContext(away) {
                site.post(to ?: entry.at, all, files.takeIf { it.isNotEmpty() })
            }
            entry.busy = null
            // Back to the page as it was, which what follows may change.
            if (answer !is Answer.Onward && shown != null && entry.page === shown) entry.page = before
            when (answer) {
                is Answer.Shown -> {
                    entry.trouble = null
                    entry.forget(place)
                    entry.page = answer.page
                    entry.asking = askedAgain(answer.page)
                    answer.page.text("done")?.let { done = it }
                    if (entry.asking == null && button?.yes("at_once") != true) entry.scroll.requestScrollToItem(0)
                }
                is Answer.Failed -> entry.trouble = answer.why
                is Answer.SignIn -> {
                    if (keeps.token == token) keeps.token = null
                    if (entry === top) signIn(entry, answer.at)
                }
                is Answer.Onward -> {
                    entry.forget(place)
                    entry.asking = null
                    onward(entry, answer)
                }
            }
        }
    }

    /** Goes where what was sent from `from` leads. */
    private fun onward(from: Entry?, answer: Answer.Onward) {
        answer.token?.let { keeps.token = it }
        answer.done?.let { done = it }
        if (answer.signedOut) {
            // What was open was theirs, and someone else may hold the phone next.
            keeps.token = null
            return home(answer.to ?: start)
        }
        answer.leavesFor?.let { leaves = it }
        val to = answer.to?.substringBefore('#')
        when {
            to == null -> if (from != null) read(from, quiet = true) else if (open.isEmpty()) open(start)
            // Someone who has gone on to another page meanwhile stays there.
            from != null && from !== top -> Unit
            from != null && pathOf(from.at) == pathOf(to) -> {
                from.at = to
                read(from, quiet = true)
            }
            else -> {
                val there = open.indexOfLast { it.at == to }
                if (there >= 0) {
                    while (open.size > there + 1) open.removeAt(open.size - 1)
                    read(open[there], quiet = true)
                } else {
                    if (from != null && from.isForm) open.remove(from)
                    open(to)
                }
            }
        }
    }

    private fun pathOf(at: String) = at.substringBefore('?')

    /** The open pages, to be opened again after the phone has put the app away. */
    fun kept(): String = JSONArray().also { all ->
        for (entry in open) {
            val answers = JSONObject()
            for ((key, sent) in entry.answers) {
                answers.put(key, JSONArray(sent.map { JSONArray(listOf(it.first, it.second)) }))
            }
            all.put(JSONObject().put("at", entry.at).put("answers", answers))
        }
    }.toString()

    fun again(kept: String) {
        if (open.isNotEmpty()) return
        val all = runCatching { JSONArray(kept) }.getOrNull().objects()
        for (one in all) {
            val entry = Entry(one.text("at")?.takeIf(::isHere) ?: continue)
            val answers = one.held("answers") ?: JSONObject()
            for (key in answers.keys()) {
                val sent = answers.getJSONArray(key)
                entry.answers[key] = (0 until sent.length()).map {
                    sent.getJSONArray(it).run { getString(0) to getString(1) }
                }
            }
            open.add(entry)
        }
        top?.let { read(it) }
    }
}

/** The place of the button whose questions `page` comes with open, since an answer was refused. */
fun askedAgain(page: JSONObject): String? {
    fun find(one: Any?): String? = when (one) {
        is JSONObject ->
            if (one.held("dialog")?.yes("open") == true) placeOf(one.sends())
            else one.keys().asSequence().filter { it != "after" }.firstNotNullOfOrNull { find(one.get(it)) }
        is JSONArray -> (0 until one.length()).firstNotNullOfOrNull { find(one.get(it)) }
        else -> null
    }
    return find(page.opt("parts"))
}
