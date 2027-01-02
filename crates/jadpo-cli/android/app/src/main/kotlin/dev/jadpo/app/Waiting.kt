package dev.jadpo.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** A button's press that the connection lost, to be sent from the page at `at` once it can be. */
class Later(val at: String, val place: String, val sends: List<Sent>, val since: Long, var tries: Int = 0)

/**
 * The presses that wait for a connection, in the order they were made, for
 * buttons with `keep_offline:`. They are kept when the app is closed, and are
 * whoever's made them: a change of who is signed in lets go of them. Each has
 * the key its button came with, so the site does it once however often it is
 * sent. It is used on one thread, and asks on `away`.
 */
class Waiting(
    private val site: Site,
    private val keeps: Keeps,
    private val away: CoroutineDispatcher,
    private val now: () -> Long = System::currentTimeMillis,
    /** Has the phone call `flush` once there is a connection, with the app closed too. */
    private val arrange: () -> Unit = {},
) {
    val all = mutableStateListOf<Later>()

    /** What the site said of those sent while nobody was looking. */
    private val said = mutableListOf<String>()

    /** Whether something that waited was let go of, and may not have been done. */
    var missed by mutableStateOf(false)

    /** What is open, which shows what came of each. */
    var heard: ((Later, Answer) -> Unit)? = null

    private val lock = Mutex()

    val isSending get() = lock.isLocked

    init {
        runCatching {
            val kept = JSONObject(keeps.waiting ?: "{}")
            for (one in kept.all("presses")) {
                val sends = one.all("sends").map { (it.text("name") ?: "") to (it.text("value") ?: "") }
                all.add(Later(one.getString("at"), one.getString("place"), sends, one.getLong("since"), one.getInt("tries")))
            }
            kept.optJSONArray("said")?.let { for (at in 0 until it.length()) said.add(it.getString(at)) }
            missed = kept.yes("missed")
        }
    }

    fun holds(at: String, place: String) = all.any { it.place == place && pathOf(it.at) == pathOf(at) }

    fun keep(at: String, place: String, sends: List<Sent>) {
        if (!holds(at, place)) all.add(Later(at, place, sends, now()))
        store()
        arrange()
    }

    /** Lets go of everything, since someone else is signed in or nobody is. */
    fun forget() {
        if (all.isEmpty()) return
        all.clear()
        missed = true
        store()
    }

    /** What to tell someone who has come back. */
    fun news(): List<String> = said.toList().also {
        said.clear()
        store()
    }

    fun told() {
        missed = false
        store()
    }

    /** Sends what waits, the first first, and says whether nothing is left. */
    suspend fun flush(): Boolean = lock.withLock { sent() }

    private suspend fun sent(): Boolean {
        while (all.isNotEmpty()) {
            val press = all.first()
            val token = keeps.token
            // The site knows a press by its key for 8 days, and nobody in particular for one.
            if (now() - press.since > if (token != null) WEEK else DAY) {
                done(press)
                missed = true
                store()
                continue
            }
            val answer = withContext(away) { site.post(press.at, press.sends, null) }
            // Let go of meanwhile.
            if (press !in all) continue
            when (answer) {
                is Answer.Failed -> {
                    if (answer.why == Trouble.NO_CONNECTION) return false
                    press.tries++
                    if (press.tries < TRIES && answer.why != Trouble.TOO_OLD) {
                        store()
                        return false
                    }
                    done(press)
                    missed = true
                }
                is Answer.SignIn -> {
                    if (keeps.token == token) keeps.token = null
                    forget()
                }
                is Answer.Shown, is Answer.Onward -> done(press)
            }
            val open = heard
            if (open != null) open(press, answer) else if (answer is Answer.Shown) answer.page.text("refused")?.let(said::add)
            store()
        }
        return true
    }

    private fun done(press: Later) {
        all.remove(press)
    }

    private fun store() {
        if (all.isEmpty() && said.isEmpty() && !missed) {
            keeps.waiting = null
            return
        }
        val presses = all.map { press ->
            val sends = press.sends.map { JSONObject().put("name", it.first).put("value", it.second) }
            JSONObject().put("at", press.at).put("place", press.place).put("sends", JSONArray(sends))
                .put("since", press.since).put("tries", press.tries)
        }
        keeps.waiting = JSONObject().put("presses", JSONArray(presses)).put("said", JSONArray(said))
            .put("missed", missed).toString()
    }

    private companion object {
        const val WEEK = 7L * 24 * 60 * 60 * 1000
        const val DAY = 20L * 60 * 60 * 1000
        const val TRIES = 5
    }
}
