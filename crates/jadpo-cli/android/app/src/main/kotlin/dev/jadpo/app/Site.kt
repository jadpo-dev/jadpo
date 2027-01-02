package dev.jadpo.app

import org.json.JSONObject
import org.json.JSONTokener
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpCookie
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.util.UUID

/** A file someone chose, to go with what is sent. */
class Chosen(val name: String, val type: String, val size: Long, val open: () -> InputStream)

/** What is kept between one opening of the app and the next. */
interface Keeps {
    /** What signs someone in. */
    var token: String?

    /** What the site asked to be kept with nobody signed in, each with when it ends. */
    var cookies: Map<String, Pair<String, Long>>

    /** What waits for a connection. */
    var waiting: String?

    /** What ends a sign-in that has gone to a provider's page, or `null`. */
    var signingIn: String?
}

/**
 * The one site this app is of. What signs someone in is sent to `site` and
 * nowhere else, and no redirect is followed, so it can't be led away.
 */
class Site(private val site: String, private val keeps: Keeps, private val languages: () -> String) {
    private val own = URI(site)

    /** `to` as a whole address. */
    fun whole(to: String): String = if (isHere(to)) site + to else to

    private fun isOwn(url: URL): Boolean {
        val port = { given: Int, of: String -> if (given != -1) given else if (of == "https") 443 else 80 }
        return url.protocol.equals(own.scheme, true) && url.host.equals(own.host, true) &&
            port(url.port, url.protocol) == port(own.port, own.scheme)
    }

    fun get(to: String): Answer = ask(to, null, null)

    /** Sends `all` to the page at `to`, with each of `files` by the question it answers. */
    fun post(to: String, all: List<Sent>, files: Map<String, Chosen>?): Answer {
        if (files == null) {
            val body = encoded(all).toByteArray()
            return ask(to, "application/x-www-form-urlencoded") { it.write(body) }
        }
        val edge = "jadpo-${UUID.randomUUID()}"
        return ask(to, "multipart/form-data; boundary=$edge") { out ->
            for ((name, value) in all) {
                out.write("--$edge\r\nContent-Disposition: form-data; name=\"${inQuotes(name)}\"\r\n\r\n${lines(value)}\r\n".toByteArray())
            }
            for ((name, file) in files) {
                val head = "--$edge\r\nContent-Disposition: form-data; name=\"${inQuotes(name)}\"; filename=\"${inQuotes(file.name)}\"\r\nContent-Type: ${file.type}\r\n\r\n"
                out.write(head.toByteArray())
                file.open().use { it.copyTo(out) }
                out.write("\r\n".toByteArray())
            }
            out.write("--$edge--\r\n".toByteArray())
        }
    }

    private fun inQuotes(text: String) =
        text.replace("\r", "%0D").replace("\n", "%0A").replace("\"", "%22")

    /** What the script of a component on the page at `to` is answered, or `null` when nothing of the site's came back. */
    fun call(to: String, all: List<Sent>): JSONObject? {
        val body = encoded(all).toByteArray()
        return exchange(to, "application/x-www-form-urlencoded", { it.write(body) }) { connection, status, text ->
            if (connection.getHeaderField("jadpo-page") == null) return@exchange null
            val got = JSONObject().put("status", status).put("unsettled", connection.getHeaderField("jadpo-unsettled") != null)
            if (text.isNotEmpty()) got.put("json", runCatching { JSONTokener(text).nextValue() }.getOrNull() ?: return@exchange null)
            got
        }
    }

    private fun ask(to: String, type: String?, write: ((java.io.OutputStream) -> Unit)?): Answer {
        if (!isHere(to)) return Answer.Failed(Trouble.NO_ANSWER)
        return exchange(to, type, write) { connection, status, text -> answerOf(status, connection.contentType, text) }
            ?: Answer.Failed(Trouble.NO_CONNECTION)
    }

    /** What `read` makes of the site's answer, or `null` when there is none. */
    private fun <T> exchange(
        to: String,
        type: String?,
        write: ((java.io.OutputStream) -> Unit)?,
        read: (HttpURLConnection, Int, String) -> T?,
    ): T? {
        if (!isHere(to)) return null
        return try {
            val connection = opened(URL(site + to))
            try {
                connection.setRequestProperty("Accept", ACCEPT)
                if (write != null) {
                    connection.requestMethod = "POST"
                    connection.doOutput = true
                    connection.setRequestProperty("Content-Type", type)
                    // A file may be too large to hold.
                    if (type != null && type.startsWith("multipart")) connection.setChunkedStreamingMode(0)
                    connection.outputStream.use(write)
                }
                val status = connection.responseCode
                keep(connection)
                val body = (if (status < 400) connection.inputStream else connection.errorStream)
                    ?.use { read(it, MOST_PAGE) } ?: ByteArray(0)
                read(connection, status, String(body, Charsets.UTF_8))
            } finally {
                connection.disconnect()
            }
        } catch (_: IOException) {
            null
        }
    }

    /** The bytes of the picture at `to`, which may be another site's. */
    fun picture(to: String): ByteArray? {
        val url = runCatching { URL(whole(to)) }.getOrNull() ?: return null
        if (url.protocol != "https" && !isOwn(url)) return null
        return try {
            val connection = opened(url)
            // One of another site's may be somewhere else by now, and is told nothing.
            if (!isOwn(url)) connection.instanceFollowRedirects = true
            try {
                if (connection.responseCode != 200) null
                else connection.inputStream.use { read(it, MOST_PICTURE) }
            } finally {
                connection.disconnect()
            }
        } catch (_: IOException) {
            null
        }
    }

    private fun opened(url: URL): HttpURLConnection {
        val connection = url.openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 10_000
        connection.readTimeout = 30_000
        if (isOwn(url)) {
            connection.setRequestProperty("Accept-Language", languages())
            keeps.token?.let { connection.setRequestProperty("Authorization", "Bearer $it") }
            val now = System.currentTimeMillis()
            val cookies = keeps.cookies.filterValues { it.second > now }
            if (cookies.isNotEmpty()) {
                connection.setRequestProperty(
                    "Cookie",
                    cookies.entries.joinToString("; ") { "${it.key}=${it.value.first}" },
                )
            }
        }
        return connection
    }

    @Synchronized
    private fun keep(connection: HttpURLConnection) {
        val now = System.currentTimeMillis()
        val kept = keeps.cookies.filterValues { it.second > now }.toMutableMap()
        val before = kept.toMap()
        for ((name, all) in connection.headerFields) {
            if (!name.equals("Set-Cookie", true)) continue
            for (one in all.flatMap { runCatching { HttpCookie.parse(it) }.getOrDefault(emptyList()) }) {
                when {
                    one.maxAge == 0L || one.value.isNullOrEmpty() -> kept.remove(one.name)
                    // One with no end is a browser's until it is closed, and here for a day.
                    one.maxAge < 0 -> kept[one.name] = one.value to now + DAY
                    else -> kept[one.name] = one.value to now + one.maxAge * 1000
                }
            }
        }
        if (kept != before) keeps.cookies = kept
    }

    private companion object {
        const val DAY = 24L * 60 * 60 * 1000
        const val MOST_PAGE = 8 * 1024 * 1024
        const val MOST_PICTURE = 24 * 1024 * 1024

        fun read(from: InputStream, most: Int): ByteArray {
            val out = ByteArrayOutputStream()
            val some = ByteArray(16 * 1024)
            while (true) {
                val got = from.read(some)
                if (got < 0) return out.toByteArray()
                if (out.size() + got > most) throw IOException("more than $most bytes")
                out.write(some, 0, got)
            }
        }
    }
}
