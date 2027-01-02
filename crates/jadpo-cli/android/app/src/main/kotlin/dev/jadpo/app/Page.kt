package dev.jadpo.app

import org.json.JSONArray
import org.json.JSONObject
import java.net.URLDecoder
import java.net.URLEncoder

/*
 * A page as the site tells it (docs/language/22-pages.md, "A page as data"):
 * what is read from it, and what is sent back. Nothing here knows of
 * Android, so all of it is tested on any computer.
 */

/** One name and value to send. */
typealias Sent = Pair<String, String>

/** What this reads of a page. What it doesn't know it leaves out. */
const val ACCEPT = "application/vnd.jadpo.page+json; version=1; platform=android"

fun JSONObject.text(name: String): String? =
    opt(name)?.takeIf { it is String || it is Number }?.toString()

fun JSONObject.yes(name: String): Boolean = optBoolean(name, false)

fun JSONObject.held(name: String): JSONObject? = optJSONObject(name)

fun JSONObject.all(name: String): List<JSONObject> = optJSONArray(name).objects()

fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull(::optJSONObject)

/** The names and values `this` is sent with. */
fun JSONObject.sends(): List<Sent> =
    all("sends").mapNotNull { one -> one.text("name")?.let { it to (one.text("value") ?: "") } }

/** What is sent for a question nobody has answered yet: what it came with. */
fun JSONObject.asCame(): List<Sent> {
    val name = text("name") ?: return emptyList()
    return when (text("kind")) {
        "none" -> emptyList()
        "stars", "switch", "one", "several", "list" ->
            all("choices").filter { it.yes("picked") }.flatMap { it.sends() }
        "dates" -> all("days").mapNotNull { day -> day.text("name")?.let { it to (day.text("value") ?: "") } }
        "basket" -> all("lines").mapNotNull { line ->
            val count = line.held("count") ?: return@mapNotNull null
            count.text("name")?.let { it to (count.text("value") ?: "") }
        }
        "file" -> held("waiting")?.sends() ?: emptyList()
        else -> listOf(name to (text("value") ?: ""))
    }
}

/** What someone has answered, by the place on the page that asks and the question there. */
typealias Answers = Map<String, List<Sent>>

/** Where the answer to the question `name` of the form at `place` is kept. */
fun answerAt(place: String, name: String) = "$place $name"

/**
 * Everything a form or a button sends: what it came with, then an answer to
 * each of what it `asks`, then what says which button was pressed. What is
 * sent for a question already, its answer replaces.
 */
fun everything(
    sends: List<Sent>,
    asks: List<JSONObject>,
    place: String,
    answers: Answers,
    pressed: List<Sent> = emptyList(),
): List<Sent> {
    val answered = asks.flatMap { asked ->
        answers[answerAt(place, asked.text("name") ?: "")] ?: asked.asCame()
    }
    val names = answered.map { it.first }.toSet()
    return sends.filter { it.first !in names } + answered + pressed
}

/** As a browser sends a form. */
fun encoded(all: List<Sent>): String =
    all.joinToString("&") { (name, value) -> "${escaped(name)}=${escaped(lines(value))}" }

/** A browser ends each line this way, whatever its computer does. */
fun lines(text: String): String = text.replace("\r\n", "\n").replace("\r", "\n").replace("\n", "\r\n")

private fun escaped(text: String): String = URLEncoder.encode(text, "UTF-8")

/** `address`, searched by `all` in place of what it was searched by. */
fun searched(address: String, all: List<Sent>): String {
    val asked = all.filter { it.second.isNotEmpty() }
    val path = address.substringBefore('#').substringBefore('?')
    return if (asked.isEmpty()) path else "$path?${encoded(asked)}"
}

/** `address` with the answer `value` to `name` in it. */
fun choosing(address: String, name: String, value: String): String {
    val now = address.substringBefore('#').substringAfter('?', "")
    val kept = now.split('&').filter { it.isNotEmpty() }.map {
        URLDecoder.decode(it.substringBefore('='), "UTF-8") to
            URLDecoder.decode(it.substringAfter('=', ""), "UTF-8")
    }
    return searched(address, kept.filter { it.first != name } + (name to value))
}

/** Whether `to` is a page of the site's own, and not another site's. */
fun isHere(to: String): Boolean =
    to.startsWith("/") && !to.startsWith("//") && !to.startsWith("/\\") && to.none { it < ' ' }

/** The components of the app's own that are anywhere on `page`. */
fun documents(page: JSONObject): Set<String> {
    fun of(one: Any?): List<String> = when (one) {
        is JSONObject -> listOfNotNull(one.text("document")) + one.keys().asSequence().flatMap { of(one.get(it)) }
        is JSONArray -> (0 until one.length()).flatMap { of(one.get(it)) }
        else -> emptyList()
    }
    return of(page.opt("parts")).toSet()
}

fun pathOf(at: String) = at.substringBefore('?')

/** What the site answered. */
sealed interface Answer {
    /** A page to draw, which says so itself when something was refused and it isn't `well`. */
    data class Shown(val page: JSONObject, val well: Boolean = true) : Answer

    /** It worked, and this is what comes next. */
    data class Onward(
        val to: String?,
        val leavesFor: String?,
        val done: String?,
        val signedOut: Boolean,
        val token: String?,
        /** What to send once a browser has led back from `leavesFor`. */
        val comesBack: JSONObject? = null,
        /** What to ask the phone for, when someone signs in with a passkey. */
        val asksPasskey: JSONObject? = null,
    ) : Answer

    /** Someone has to sign in first, at the page at `at`. */
    data class SignIn(val at: String) : Answer

    data class Failed(val why: Trouble) : Answer
}

enum class Trouble {
    /** Nothing was heard from the site. */
    NO_CONNECTION,

    /** The site answered with something that isn't a page. */
    NO_ANSWER,

    /** The site no longer speaks to an app this old. */
    TOO_OLD,
}

/** What the answer `status`, with `body`, comes to. */
fun answerOf(status: Int, type: String?, body: String): Answer {
    if (status == 406) return Answer.Failed(Trouble.TOO_OLD)
    val ours = type?.substringBefore(';')?.trim() == ACCEPT.substringBefore(';')
    val page = if (ours) runCatching { JSONObject(body) }.getOrNull() else null
    if (page == null) return Answer.Failed(Trouble.NO_ANSWER)
    // One that says where to sign in may say why too, and leads there all the same.
    page.text("sign_in")?.let { if (isHere(it)) return Answer.SignIn(it) }
    val to = page.text("goes_to")
    val leaves = page.text("leaves_for")
    val passkey = page.held("asks_passkey")
    if (to != null || leaves != null || passkey != null) {
        return Answer.Onward(
            to?.takeIf(::isHere),
            leaves?.takeIf { it.startsWith("https://") || it.startsWith("http://") },
            page.text("done"),
            page.yes("signed_out"),
            page.text("token"),
            page.held("comes_back"),
            passkey,
        )
    }
    return if (page.has("title") || page.has("parts")) Answer.Shown(page, status < 400) else Answer.Failed(Trouble.NO_ANSWER)
}

/**
 * `page` as it will be once the button `press` has done what it does, for
 * one that shows its result at once; `null` for any other. `button` is the
 * one pressed, since many rows have one of the same name.
 */
fun atOnce(page: JSONObject, button: JSONObject): JSONObject? {
    val press = button.text("press") ?: return null
    if (!button.yes("at_once")) return null
    page.all("after").firstOrNull { it.text("press") == press }?.let { after ->
        val whole = JSONObject(page.toString())
        whole.remove("parts")
        for (name in listOf("title", "parts")) after.opt(name)?.let { whole.put(name, it) }
        return whole
    }
    var found = false
    fun changed(one: Any?): Any? = when (one) {
        is JSONObject -> {
            val after = one.all("after").firstOrNull { it.text("press") == press }
            if (after != null && one.all("buttons").any { it === button }) {
                found = true
                after.held("row")
            } else {
                val out = JSONObject()
                for (name in one.keys()) changed(one.get(name))?.let { out.put(name, it) }
                out
            }
        }
        is JSONArray -> {
            val out = JSONArray()
            for (at in 0 until one.length()) changed(one.get(at))?.let { out.put(it) }
            out
        }
        else -> one
    }
    val whole = changed(page) as? JSONObject
    return whole.takeIf { found }
}
