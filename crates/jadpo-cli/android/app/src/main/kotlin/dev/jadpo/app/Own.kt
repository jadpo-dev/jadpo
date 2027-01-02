package dev.jadpo.app

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import org.json.JSONObject

/** Higher than any component is, in case one grows with the room it is given. */
private const val HIGHEST = 8_000

/** The components of a page that is on screen, each as it is even when it has been scrolled past. */
class Owns {
    private val all = mutableMapOf<String, Own>()

    /** How many the phone has ended, each to be made again. */
    private var ended by mutableIntStateOf(0)

    /** The height of the last one, which one with newer data most likely has too. */
    var height = 1

    fun of(document: String, make: () -> Own): Pair<Int, Own> = ended to (all[document] ?: make().also { all[document] = it })

    fun gone(own: Own) {
        all.entries.removeAll { it.value === own }
        own.view.destroy()
        ended++
    }

    /** Lets go of those that aren't among `documents`, since the page has newer ones. */
    fun only(documents: Set<String>) {
        for (old in all.keys - documents) all.remove(old)?.view?.destroy()
    }

    fun end() {
        all.values.forEach { it.view.destroy() }
        all.clear()
    }
}

val LocalOwns = staticCompositionLocalOf<Owns> { error("no page") }

/**
 * A component of the app's own, which is HTML and a script. It is the
 * document the site made for it and nothing else: it is given nothing that
 * signs anyone in, opens no other page, and asks the site only for what its
 * page lists, which this asks for it.
 */
class Own(context: Context, document: String, private val pages: Pages, private val entry: Entry, private val owns: Owns) {
    var height by mutableIntStateOf(owns.height)

    @SuppressLint("SetJavaScriptEnabled")
    val view = WebView(context).apply {
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        setBackgroundColor(Color.TRANSPARENT)
        isVerticalScrollBarEnabled = false
        CookieManager.getInstance().setAcceptCookie(false)
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        addJavascriptInterface(Told(), "jadpoApp")
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val to = request.url.toString()
                // Somewhere someone pressed, and not where a script would go by itself.
                if (request.hasGesture()) pages.open(onSite(BuildConfig.SITE, to) ?: to)
                return true
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                owns.gone(this@Own)
                return true
            }
        }
        loadDataWithBaseURL(BuildConfig.SITE + entry.at, document, "text/html", "utf-8", null)
    }

    private inner class Told {
        /** What the component says, on a thread of its own. */
        @JavascriptInterface
        fun postMessage(text: String) {
            view.post { runCatching { JSONObject(text) }.getOrNull()?.let(::told) }
        }
    }

    private fun told(what: JSONObject) {
        if (what.has("height")) {
            height = what.optInt("height").coerceIn(1, HIGHEST)
            owns.height = height
        }
        what.text("said")?.let { pages.done = it }
        val call = what.text("call") ?: return
        val number = what.optInt("number")
        pages.call(entry, call, what.text("sent") ?: "{}", what.text("key") ?: return) { got ->
            view.evaluateJavascript("jadpo.answer($number, ${got ?: "null"})", null)
        }
    }
}

@Composable
fun OwnPart(document: String, doing: Doing) {
    val owns = LocalOwns.current
    val context = LocalContext.current
    val (made, own) = owns.of(document) { Own(context, document, doing.pages, doing.entry, owns) }
    key(document, made) {
        AndroidView(
            factory = {
                (own.view.parent as? ViewGroup)?.removeView(own.view)
                own.view
            },
            modifier = Modifier.fillMaxWidth().height(own.height.dp),
        )
    }
}
